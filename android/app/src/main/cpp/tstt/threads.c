/* Optional thread pool (pthreads). Off by default: a model runs on the calling thread until tstt_set_threads(m, n)
 * with n > 1. Build with -DTSTT_NO_THREADS (WASM, bare-metal, the plain `cc -DTSTT_SCALAR` one-liner, platforms
 * without pthreads) to compile it out; tstt_pool_new then returns NULL and everything runs serially.
 *
 * Work is a list of independent tasks [0, ntasks) handed out dynamically through an atomic counter, so a slow core
 * (an efficiency core on Apple / Intel hybrid CPUs) just takes fewer tasks. Which thread runs a task never changes
 * its result: the callers split work only along boundaries where every output is computed the same way, so results
 * are bit-identical for any thread count (tests/run_tests.sh checks this).
 *
 * Workers spin for a short while after each job (the forward pass issues jobs every few microseconds), then sleep
 * on a condition variable, so an idle loaded model costs no CPU. */
#include <stdlib.h>
#include "internal.h"

/* WASM: threads only in the wasm32-wasip1-threads build (-pthread defines _REENTRANT; wasm/build.sh "mt" variants). */
#if defined(TSTT_NO_THREADS) || (defined(__wasm__) && !defined(_REENTRANT)) || defined(TSTT_SCALAR)
struct tstt_pool { int n; };
tstt_pool *tstt_pool_new(int n) { (void)n; return NULL; }
void tstt_pool_free(tstt_pool *p) { (void)p; }
int tstt_pool_size(const tstt_pool *p) { (void)p; return 1; }
void tstt_pool_run(tstt_pool *p, int ntasks, void (*fn)(void *, int, int), void *arg) {
    (void)p;
    for (int t = 0; t < ntasks; t++) fn(arg, t, 0);
}
#else
#include <pthread.h>
#if defined(__APPLE__)
#include <pthread/qos.h>
#endif
#if defined(__x86_64__) || defined(__i386__)
#include <immintrin.h>
#define CPU_RELAX() _mm_pause()
#elif defined(__aarch64__) || defined(__arm__)
#define CPU_RELAX() __asm__ __volatile__("yield")
#else
#define CPU_RELAX() ((void)0)
#endif
#define LD(p) __atomic_load_n(p, __ATOMIC_ACQUIRE)
#define ST(p, v) __atomic_store_n(p, v, __ATOMIC_RELEASE)
#define ADD(p, v) __atomic_fetch_add(p, v, __ATOMIC_ACQ_REL)
#define SC_ADD(p, v) __atomic_fetch_add(p, v, __ATOMIC_SEQ_CST)
#define SC_LD(p) __atomic_load_n(p, __ATOMIC_SEQ_CST)
#ifndef SPIN
#define SPIN 20000 /* polls before a worker sleeps (roughly 50-200 us) */
#endif
#define LINE 64

/* The fields every worker writes (next, done) and the job fields every spinning worker reads (gen, fn, arg, ntasks)
 * are on separate cache lines, so a task claim does not invalidate the line the spinners poll. */
struct tstt_pool {
    int n; /* threads including the caller */
    pthread_t *th;
    pthread_mutex_t mu;
    pthread_cond_t cv;
    char pad0[LINE];
    int gen, stop; /* gen: job generation (atomic) */
    /* current job */
    void (*fn)(void *, int, int);
    void *arg;
    int ntasks;
    char pad1[LINE];
    int next; /* task counter (atomic) */
    char pad2[LINE];
    int done; /* workers finished with this job (atomic) */
    char pad3[LINE];
    int sleeping; /* workers in (or about to enter) the condition wait (atomic; changed under mu) */
    char pad4[LINE];
};

typedef struct { tstt_pool *p; int id; } wstart_t;

static void work(tstt_pool *p, int id) {
    int t;
    while ((t = ADD(&p->next, 1)) < p->ntasks) p->fn(p->arg, t, id);
}

static void *worker(void *a) {
    tstt_pool *p = ((wstart_t *)a)->p;
    const int id = ((wstart_t *)a)->id;
    free(a);
#if defined(__APPLE__)
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0); /* prefer performance cores */
#endif
    int seen = 0;
    for (;;) {
        int g = LD(&p->gen);
        for (int i = 0; g == seen && i < SPIN; i++) { CPU_RELAX(); g = LD(&p->gen); }
        if (g == seen) {
            /* Going to sleep. sleeping++ then re-check gen, both sequentially consistent; the caller does gen++ then
             * reads sleeping. One of the two sees the other: either this worker sees the new job, or the caller sees
             * a sleeper and broadcasts under mu (which this worker holds until it waits). */
            pthread_mutex_lock(&p->mu);
            SC_ADD(&p->sleeping, 1);
            while ((g = SC_LD(&p->gen)) == seen && !LD(&p->stop)) pthread_cond_wait(&p->cv, &p->mu);
            SC_ADD(&p->sleeping, -1);
            pthread_mutex_unlock(&p->mu);
        }
        if (LD(&p->stop)) return NULL;
        seen = g;
        work(p, id);
        ADD(&p->done, 1);
    }
}

tstt_pool *tstt_pool_new(int n) {
    if (n < 2) return NULL;
    if (n > 64) n = 64;
    tstt_pool *p = (tstt_pool *)calloc(1, sizeof *p);
    if (!p) return NULL;
    p->th = (pthread_t *)calloc((size_t)n, sizeof(pthread_t));
    if (!p->th) { free(p); return NULL; }
    if (pthread_mutex_init(&p->mu, NULL)) { free(p->th); free(p); return NULL; }
    if (pthread_cond_init(&p->cv, NULL)) { pthread_mutex_destroy(&p->mu); free(p->th); free(p); return NULL; }
    p->n = 1;
    for (int i = 1; i < n; i++) {
        wstart_t *s = (wstart_t *)malloc(sizeof *s);
        if (!s) break;
        s->p = p, s->id = i;
        pthread_attr_t at, *pa = NULL;
#if defined(__wasm__)
        /* WebAssembly has no guard pages: an overflowing thread stack silently overwrites the heap. wasi-libc's
         * default thread stack is small, so give workers 1 MiB, like the main thread (wasm/build.sh). */
        if (!pthread_attr_init(&at)) { pthread_attr_setstacksize(&at, 1 << 20); pa = &at; }
#else
        (void)at;
#endif
        int err = pthread_create(&p->th[i], pa, worker, s);
        if (pa) pthread_attr_destroy(pa);
        if (err) { free(s); break; }
        p->n++;
    }
    if (p->n < 2) { tstt_pool_free(p); return NULL; }
    return p;
}

void tstt_pool_free(tstt_pool *p) {
    if (!p) return;
    pthread_mutex_lock(&p->mu);
    ST(&p->stop, 1);
    pthread_cond_broadcast(&p->cv);
    pthread_mutex_unlock(&p->mu);
    for (int i = 1; i < p->n; i++) pthread_join(p->th[i], NULL);
    pthread_cond_destroy(&p->cv);
    pthread_mutex_destroy(&p->mu);
    free(p->th);
    free(p);
}

int tstt_pool_size(const tstt_pool *p) { return p ? p->n : 1; }

void tstt_pool_run(tstt_pool *p, int ntasks, void (*fn)(void *, int, int), void *arg) {
    if (!p || ntasks <= 1) {
        for (int t = 0; t < ntasks; t++) fn(arg, t, 0);
        return;
    }
    p->fn = fn, p->arg = arg, p->ntasks = ntasks;
    ST(&p->next, 0);
    ST(&p->done, 0);
    SC_ADD(&p->gen, 1); /* publish the job */
    if (SC_LD(&p->sleeping)) { /* wake sleepers; with all workers spinning (back-to-back jobs) the mutex is skipped */
        pthread_mutex_lock(&p->mu);
        pthread_cond_broadcast(&p->cv);
        pthread_mutex_unlock(&p->mu);
    }
    work(p, 0);
    while (LD(&p->done) < p->n - 1) CPU_RELAX(); /* every worker takes part in every job, then reports */
}
#endif
