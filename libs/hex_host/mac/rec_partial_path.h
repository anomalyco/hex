// Shared sibling `.partial.mp4` atomic-save helpers for screen recording and export (#4281, #4389).
// Keeps the `.mp4` extension so AVAssetWriter / AVAssetExportSession accept the staged URL directly.
#ifndef HEX_REC_PARTIAL_PATH_H
#define HEX_REC_PARTIAL_PATH_H

#import <Foundation/Foundation.h>
#include <errno.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>

static inline NSString *hex_rec_partial_filename(NSString *prefix, pid_t pid, uint64_t seq, uint32_t nonce) {
    NSString *tag = (prefix.length > 0) ? prefix : @"hex-rec";
    return [NSString stringWithFormat:@".%@-%d-%llu-%08x.partial.mp4",
            tag, (int)pid, (unsigned long long)seq, (unsigned int)nonce];
}

// Returns a unique, non-existent hidden sibling `.partial.mp4` URL in destURL's directory.
// Does not pre-create the file because AVAssetWriter refuses to overwrite an existing 0-byte file.
static inline NSURL *hex_rec_partial_url(NSURL *destURL, NSString *prefix) {
    if (!destURL || !destURL.isFileURL) return nil;
    NSString *path = destURL.path;
    if (path.length == 0 || [path hasSuffix:@"/"]) return nil;
    NSString *base = path.lastPathComponent;
    if (base.length == 0 || [base isEqualToString:@"."] || [base isEqualToString:@".."]) return nil;
    NSString *parent = path.stringByDeletingLastPathComponent;
    if (parent.length == 0) parent = @".";

    static _Atomic uint64_t g_hex_partial_seq = 0;
    pid_t pid = getpid();
    for (int attempt = 0; attempt < 64; attempt++) {
        uint64_t seq = atomic_fetch_add_explicit(&g_hex_partial_seq, 1u, memory_order_relaxed);
        uint32_t nonce = arc4random();
        NSString *name = hex_rec_partial_filename(prefix, pid, seq, nonce);
        NSString *cand = [parent stringByAppendingPathComponent:name];
        const char *fs = cand.fileSystemRepresentation;
        if (!fs || fs[0] == '\0') return nil;
        struct stat st;
        if (lstat(fs, &st) != 0 && errno == ENOENT) {
            return [NSURL fileURLWithPath:cand isDirectory:NO];
        }
    }
    return nil;
}

// Removes a staged `.partial.mp4` file (or symlink), never a directory. Missing files return YES.
static inline BOOL hex_rec_remove_partial_path(const char *path) {
    if (!path || path[0] == '\0') return NO;
    struct stat st;
    if (lstat(path, &st) != 0) return (errno == ENOENT);
    if (S_ISDIR(st.st_mode)) return NO;
    return (unlink(path) == 0 || errno == ENOENT);
}

static inline BOOL hex_rec_remove_partial_url(NSURL *url) {
    if (!url || !url.isFileURL) return NO;
    const char *fs = url.path.fileSystemRepresentation;
    return hex_rec_remove_partial_path(fs);
}

// Tightens `tmp` to owner-only (0600) and atomically publishes it to `dst` without overwriting.
static inline BOOL hex_rec_publish_partial_excl(const char *tmp, const char *dst, int *outErrno) {
    if (!tmp || tmp[0] == '\0' || !dst || dst[0] == '\0') {
        if (outErrno) *outErrno = EINVAL;
        return NO;
    }
    if (chmod(tmp, S_IRUSR | S_IWUSR) != 0) {
        if (outErrno) *outErrno = errno;
        return NO;
    }
    if (renamex_np(tmp, dst, RENAME_EXCL) == 0) {
        if (outErrno) *outErrno = 0;
        return YES;
    }
    int e = errno;
    if (e == ENOTSUP) {
        struct stat st;
        if (lstat(dst, &st) == 0) {
            if (outErrno) *outErrno = EEXIST;
            return NO;
        }
        if (rename(tmp, dst) == 0) {
            if (outErrno) *outErrno = 0;
            return YES;
        }
        e = errno;
    }
    if (outErrno) *outErrno = e;
    return NO;
}

#endif // HEX_REC_PARTIAL_PATH_H
