// Opt-in macOS screenshot shortcut replacement (com.apple.symbolichotkeys).
// Replaces only matching enabled Apple screenshot entries:
//   28  = Save picture of screen as a file (Shift+Cmd+3, kVK 20)
//   30  = Save picture of selected area as a file (Shift+Cmd+4, kVK 21)
//   184 = Screenshot and recording options (Shift+Cmd+5, kVK 23)
// Clipboard entries (29, 31) and customized/disabled entries are left untouched.
// Pure backup/transform logic is parameterized over HexShkOps so unit tests run
// with -DHEX_SHK_TEST_ONLY and can never touch CFPreferences or activateSettings.

#import "hex_host.h"
#import <Foundation/Foundation.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <signal.h>
#include <spawn.h>
#include <stdatomic.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#ifndef HEX_SHK_TEST_ONLY
extern char **environ;
#endif

static const uint32_t kHexShkBackupVersion = 1u;
static const uint32_t kHexShkScreenId = 28u;
static const uint32_t kHexShkAreaId = 30u;
static const uint32_t kHexShkToolbarId = 184u;
static const uint32_t kHexShkTargetIds[3] = { 184u, 30u, 28u };

static const uint64_t kHexShkShift = 1uLL << 17;
static const uint64_t kHexShkControl = 1uLL << 18;
static const uint64_t kHexShkOption = 1uLL << 19;
static const uint64_t kHexShkCommand = 1uLL << 20;
static const uint64_t kHexShkModifiers = (1uLL << 17) | (1uLL << 18) | (1uLL << 19) | (1uLL << 20);
static const size_t kHexShkMaxBackupBytes = 256u * 1024u;
static const size_t kHexShkMaxHexMetaBytes = 4096u;

typedef struct {
    void *ctx;
    BOOL (*preflight)(void *ctx);
    // Returns YES on success and sets *out_dict to a snapshot of AppleSymbolicHotKeys (or nil if absent).
    BOOL (*read_all)(void *ctx, NSDictionary<NSString *, id> * * out_dict);
    // Applies changes: value is an NSDictionary to set, or [NSNull null] to remove the key.
    BOOL (*write_changes)(void *ctx, NSDictionary<NSString *, id> *changes);
    BOOL (*activate)(void *ctx);
} HexShkOps;

static BOOL hex_shk_target_keycode(uint32_t hk_id, uint16_t *out_kc) {
    if (hk_id == kHexShkScreenId) { *out_kc = 20u; return YES; }
    if (hk_id == kHexShkAreaId) { *out_kc = 21u; return YES; }
    if (hk_id == kHexShkToolbarId) { *out_kc = 23u; return YES; }
    return NO;
}

static NSString *hex_shk_id_key(uint32_t hk_id) {
    return [NSString stringWithFormat:@"%u", hk_id];
}

static BOOL hex_shk_num_to_u64(id obj, uint64_t *out) {
    if (![obj isKindOfClass:[NSNumber class]]) return NO;
    if (CFGetTypeID((__bridge CFTypeRef)obj) == CFBooleanGetTypeID()) return NO;
    NSNumber *num = (NSNumber *)obj;
    const char *t = num.objCType;
    if (t && (t[0] == 'f' || t[0] == 'd')) {
        double d = num.doubleValue;
        if (!isfinite(d) || d < 0.0 || floor(d) != d || d >= 18446744073709551616.0) return NO;
        *out = (uint64_t)d;
        return YES;
    }
    if (t && (t[0] == 'c' || t[0] == 's' || t[0] == 'i' || t[0] == 'l' || t[0] == 'q')) {
        long long v = num.longLongValue;
        if (v < 0) return NO;
        *out = (uint64_t)v;
        return YES;
    }
    *out = num.unsignedLongLongValue;
    return YES;
}

static BOOL hex_shk_entry_matches_target(uint32_t hk_id, id entry, BOOL *out_matches) {
    uint16_t want_kc = 0;
    if (!hex_shk_target_keycode(hk_id, &want_kc)) return NO;
    if (!entry || entry == [NSNull null]) {
        *out_matches = YES;
        return YES;
    }
    if (![entry isKindOfClass:[NSDictionary class]]) return NO;
    NSDictionary *dict = (NSDictionary *)entry;

    id enabled_obj = dict[@"enabled"];
    BOOL enabled = YES;
    if (enabled_obj != nil) {
        if (![enabled_obj isKindOfClass:[NSNumber class]]) return NO;
        enabled = [(NSNumber *)enabled_obj boolValue];
    }
    if (!enabled) {
        *out_matches = NO;
        return YES;
    }

    uint16_t code = want_kc;
    uint64_t mods = kHexShkCommand | kHexShkShift;
    id val_obj = dict[@"value"];
    if (val_obj != nil) {
        if (![val_obj isKindOfClass:[NSDictionary class]]) return NO;
        id params_obj = ((NSDictionary *)val_obj)[@"parameters"];
        if (params_obj != nil) {
            if (![params_obj isKindOfClass:[NSArray class]]) return NO;
            NSArray *params = (NSArray *)params_obj;
            if (params.count < 3) return NO;
            uint64_t raw_code = 0;
            uint64_t raw_mods = 0;
            if (!hex_shk_num_to_u64(params[1], &raw_code) || raw_code > 65535u) return NO;
            if (!hex_shk_num_to_u64(params[2], &raw_mods)) return NO;
            code = (uint16_t)raw_code;
            mods = raw_mods;
        }
    }
    (void)kHexShkControl;
    (void)kHexShkOption;
    *out_matches = (code == want_kc) && ((mods & kHexShkModifiers) == (kHexShkCommand | kHexShkShift));
    return YES;
}

static NSDictionary *hex_shk_disabled_entry(NSDictionary * before) {
    NSMutableDictionary *copy = before ? [before mutableCopy] : [NSMutableDictionary dictionary];
    copy[@"enabled"] = @NO;
    return [copy copy];
}

static BOOL hex_shk_entries_equal(id a, id b) {
    BOOL a_nil = (!a || a == [NSNull null]);
    BOOL b_nil = (!b || b == [NSNull null]);
    if (a_nil || b_nil) return a_nil == b_nil;
    return [a isEqual:b];
}

static NSArray<NSDictionary *> * hex_shk_plan_disable(NSDictionary<NSString *, id> * all) {
    NSMutableArray<NSDictionary *> *os = [NSMutableArray array];
    for (size_t i = 0; i < 3; i++) {
        uint32_t hk_id = kHexShkTargetIds[i];
        id before = all ? all[hex_shk_id_key(hk_id)] : nil;
        BOOL matches = NO;
        if (!hex_shk_entry_matches_target(hk_id, before, &matches)) return nil;
        if (!matches) continue;
        if (before && before != [NSNull null]) {
            if (![NSPropertyListSerialization propertyList:before isValidForFormat:NSPropertyListXMLFormat_v1_0]) {
                return nil;
            }
            [os addObject:@{ @"id": @(hk_id), @"present": @YES, @"before": before }];
        } else {
            [os addObject:@{ @"id": @(hk_id), @"present": @NO }];
        }
    }
    return [os copy];
}

static BOOL hex_shk_validate_backup(id obj, NSString * * out_hex_before,
                                    NSArray<NSDictionary *> * * out_os) {
    if (![obj isKindOfClass:[NSDictionary class]]) return NO;
    NSDictionary *root = (NSDictionary *)obj;
    if (root.count != 3) return NO;
    uint64_t ver = 0;
    if (!hex_shk_num_to_u64(root[@"version"], &ver) || ver != kHexShkBackupVersion) return NO;
    id hex_obj = root[@"hex_before"];
    if (![hex_obj isKindOfClass:[NSString class]]) return NO;
    NSString *hex_before = (NSString *)hex_obj;
    if ([hex_before lengthOfBytesUsingEncoding:NSUTF8StringEncoding] == 0 ||
        [hex_before lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > kHexShkMaxHexMetaBytes) {
        return NO;
    }
    id os_obj = root[@"os"];
    if (![os_obj isKindOfClass:[NSArray class]]) return NO;
    NSArray *os = (NSArray *)os_obj;
    if (os.count > 3) return NO;

    uint32_t seen_mask = 0;
    for (id item_obj in os) {
        if (![item_obj isKindOfClass:[NSDictionary class]]) return NO;
        NSDictionary *item = (NSDictionary *)item_obj;
        uint64_t raw_id = 0;
        if (!hex_shk_num_to_u64(item[@"id"], &raw_id)) return NO;
        uint32_t bit = 0;
        if (raw_id == kHexShkScreenId) bit = 1u;
        else if (raw_id == kHexShkAreaId) bit = 2u;
        else if (raw_id == kHexShkToolbarId) bit = 4u;
        else return NO;
        if ((seen_mask & bit) != 0) return NO;
        seen_mask |= bit;

        id pres_obj = item[@"present"];
        if (![pres_obj isKindOfClass:[NSNumber class]]) return NO;
        BOOL present = [(NSNumber *)pres_obj boolValue];
        if (present) {
            if (item.count != 3) return NO;
            id before = item[@"before"];
            if (![before isKindOfClass:[NSDictionary class]]) return NO;
            BOOL matches = NO;
            if (!hex_shk_entry_matches_target((uint32_t)raw_id, before, &matches) || !matches) return NO;
        } else {
            if (item.count != 2) return NO;
        }
    }
    if (out_hex_before) *out_hex_before = hex_before;
    if (out_os) *out_os = os;
    return YES;
}

static void hex_shk_sync_parent(NSString *path) {
    NSString *parent = [path stringByDeletingLastPathComponent];
    if (parent.length == 0) return;
    int dfd = open(parent.fileSystemRepresentation, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    if (dfd >= 0) {
        (void)fsync(dfd);
        close(dfd);
    }
}

static BOOL hex_shk_backup_exists(NSString *path) {
    struct stat st;
    if (lstat(path.fileSystemRepresentation, &st) == 0) return YES;
    return errno != ENOENT;
}

static BOOL hex_shk_write_all_fd(int fd, const uint8_t *buf, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t n = write(fd, buf + off, len - off);
        if (n < 0) {
            if (errno == EINTR) continue;
            return NO;
        }
        off += (size_t)n;
    }
    return YES;
}

static BOOL hex_shk_backup_write_new(NSString *path, NSDictionary *backup) {
    if (path.length == 0 || hex_shk_backup_exists(path)) return NO;
    NSString *parent = [path stringByDeletingLastPathComponent];
    NSString *leaf = [path lastPathComponent];
    if (parent.length == 0 || leaf.length == 0 || [leaf isEqualToString:@"/"] ||
        [leaf isEqualToString:@"."] || [leaf isEqualToString:@".."]) {
        return NO;
    }
    NSError *err = nil;
    NSDictionary *attrs = @{ NSFilePosixPermissions: @(0700) };
    if (![[NSFileManager defaultManager] createDirectoryAtPath:parent
                                   withIntermediateDirectories:YES
                                                    attributes:attrs
                                                         error:&err]) {
        return NO;
    }
    NSData *data = [NSPropertyListSerialization dataWithPropertyList:backup
                                                              format:NSPropertyListXMLFormat_v1_0
                                                             options:0
                                                               error:&err];
    if (!data || data.length == 0 || data.length > kHexShkMaxBackupBytes) return NO;

    static atomic_uint_fast64_t g_tmp_seq = 0;
    int fd = -1;
    NSString *tmp_path = nil;
    for (int attempt = 0; attempt < 16; attempt++) {
        uint64_t seq = atomic_fetch_add_explicit(&g_tmp_seq, 1u, memory_order_relaxed);
        NSString *cand = [parent stringByAppendingPathComponent:
            [NSString stringWithFormat:@".%@.tmp-%d-%llu", leaf, (int)getpid(), (unsigned long long)seq]];
        fd = open(cand.fileSystemRepresentation, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
        if (fd >= 0) { tmp_path = cand; break; }
        if (errno != EEXIST) return NO;
    }
    if (fd < 0 || !tmp_path) return NO;

    BOOL ok = (fchmod(fd, 0600) == 0);
    struct stat st;
    if (ok) ok = (fstat(fd, &st) == 0 && (st.st_mode & 0777) == 0600);
    if (ok) ok = hex_shk_write_all_fd(fd, (const uint8_t *)data.bytes, data.length);
    if (ok) ok = (fsync(fd) == 0);
    if (close(fd) != 0) ok = NO;
    if (ok) ok = (link(tmp_path.fileSystemRepresentation, path.fileSystemRepresentation) == 0);
    (void)unlink(tmp_path.fileSystemRepresentation);
    if (ok) hex_shk_sync_parent(path);
    return ok;
}

static BOOL hex_shk_backup_load(NSString *path, NSString * * out_hex_before,
                                NSArray<NSDictionary *> * * out_os) {
    if (path.length == 0) return NO;
    struct stat lst;
    if (lstat(path.fileSystemRepresentation, &lst) != 0) return NO;
    if (!S_ISREG(lst.st_mode) || (lst.st_mode & 0077) != 0) return NO;
    if (lst.st_size <= 0 || (uint64_t)lst.st_size > kHexShkMaxBackupBytes) return NO;

    int fd = open(path.fileSystemRepresentation, O_RDONLY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return NO;
    struct stat fst;
    if (fstat(fd, &fst) != 0 || !S_ISREG(fst.st_mode) || (fst.st_mode & 0077) != 0 ||
        fst.st_size <= 0 || (uint64_t)fst.st_size > kHexShkMaxBackupBytes) {
        close(fd);
        return NO;
    }
    NSMutableData *data = [NSMutableData dataWithCapacity:(NSUInteger)fst.st_size];
    uint8_t buf[4096];
    for (;;) {
        ssize_t n = read(fd, buf, sizeof(buf));
        if (n < 0) {
            if (errno == EINTR) continue;
            close(fd);
            return NO;
        }
        if (n == 0) break;
        if (data.length + (NSUInteger)n > kHexShkMaxBackupBytes) {
            close(fd);
            return NO;
        }
        [data appendBytes:buf length:(NSUInteger)n];
    }
    close(fd);

    NSError *err = nil;
    id plist = [NSPropertyListSerialization propertyListWithData:data
                                                         options:NSPropertyListImmutable
                                                          format:NULL
                                                           error:&err];
    if (!plist) return NO;
    return hex_shk_validate_backup(plist, out_hex_before, out_os);
}

static BOOL hex_shk_backup_remove(NSString *path) {
    if (unlink(path.fileSystemRepresentation) != 0 && errno != ENOENT) return NO;
    hex_shk_sync_parent(path);
    return YES;
}

static BOOL hex_shk_verify(const HexShkOps *ops, NSDictionary<NSString *, id> *expected) {
    NSDictionary<NSString *, id> *actual = nil;
    if (!ops->read_all(ops->ctx, &actual)) return NO;
    for (NSString *key in expected) {
        id want = expected[key];
        id got = actual ? actual[key] : nil;
        if (!hex_shk_entries_equal(got, want)) return NO;
    }
    return YES;
}

static BOOL hex_shk_apply(const HexShkOps *ops, NSDictionary<NSString *, id> *changes) {
    if (changes.count == 0) return YES;
    if (!ops->write_changes(ops->ctx, changes)) return NO;
    if (!hex_shk_verify(ops, changes)) return NO;
    return ops->activate(ops->ctx);
}

static BOOL hex_shk_revert(const HexShkOps *ops, NSDictionary<NSString *, id> *targets, BOOL reactivate) {
    if (targets.count == 0) return YES;
    NSDictionary<NSString *, id> *current = nil;
    if (!ops->read_all(ops->ctx, &current)) return NO;
    NSMutableDictionary<NSString *, id> *diff = [NSMutableDictionary dictionary];
    for (NSString *key in targets) {
        id want = targets[key];
        id now = current ? current[key] : nil;
        if (!hex_shk_entries_equal(now, want)) diff[key] = want;
    }
    if (diff.count == 0) return YES;
    if (!ops->write_changes(ops->ctx, diff)) return NO;
    if (!hex_shk_verify(ops, diff)) return NO;
    return reactivate ? ops->activate(ops->ctx) : YES;
}

static BOOL hex_shk_replace_with_ops(const HexShkOps *ops, NSString *backup_path, NSString *hex_before) {
    if (!ops || backup_path.length == 0 || hex_before.length == 0) return NO;
    if (hex_shk_backup_exists(backup_path)) return NO;
    NSDictionary<NSString *, id> *all = nil;
    if (!ops->read_all(ops->ctx, &all)) return NO;
    NSArray<NSDictionary *> *os = hex_shk_plan_disable(all);
    if (!os) return NO;

    NSDictionary *backup = @{
        @"version": @(kHexShkBackupVersion),
        @"hex_before": hex_before,
        @"os": os,
    };
    if (!hex_shk_validate_backup(backup, NULL, NULL)) return NO;

    NSMutableDictionary<NSString *, id> *changes = [NSMutableDictionary dictionary];
    NSMutableDictionary<NSString *, id> *rollback = [NSMutableDictionary dictionary];
    for (NSDictionary *item in os) {
        uint32_t hk_id = [item[@"id"] unsignedIntValue];
        NSString *key = hex_shk_id_key(hk_id);
        BOOL present = [item[@"present"] boolValue];
        NSDictionary *before = present ? item[@"before"] : nil;
        changes[key] = hex_shk_disabled_entry(before);
        rollback[key] = before ? (id)before : (id)[NSNull null];
    }
    if (changes.count > 0 && !ops->preflight(ops->ctx)) return NO;
    if (!hex_shk_backup_write_new(backup_path, backup)) return NO;
    if (!hex_shk_apply(ops, changes)) {
        if (hex_shk_revert(ops, rollback, NO)) {
            (void)hex_shk_backup_remove(backup_path);
        }
        return NO;
    }
    return YES;
}

static BOOL hex_shk_restore_with_ops(const HexShkOps *ops, NSString *backup_path) {
    if (!ops || backup_path.length == 0) return NO;
    NSArray<NSDictionary *> *os = nil;
    if (!hex_shk_backup_load(backup_path, NULL, &os)) return NO;

    NSDictionary<NSString *, id> *current = nil;
    if (os.count > 0 && !ops->read_all(ops->ctx, &current)) return NO;

    NSMutableDictionary<NSString *, id> *restore = [NSMutableDictionary dictionary];
    NSMutableDictionary<NSString *, id> *rollback = [NSMutableDictionary dictionary];
    for (NSDictionary *item in os) {
        uint32_t hk_id = [item[@"id"] unsignedIntValue];
        NSString *key = hex_shk_id_key(hk_id);
        BOOL present = [item[@"present"] boolValue];
        NSDictionary *before = present ? item[@"before"] : nil;
        NSDictionary *applied = hex_shk_disabled_entry(before);
        id now = current ? current[key] : nil;
        id want = before ? (id)before : (id)[NSNull null];
        // Only restore entries that still hold the exact disabled value we wrote.
        if (hex_shk_entries_equal(now, applied) && !hex_shk_entries_equal(now, want)) {
            restore[key] = want;
            rollback[key] = applied;
        }
    }
    if (restore.count > 0 && !ops->preflight(ops->ctx)) return NO;
    if (!hex_shk_apply(ops, restore)) {
        (void)hex_shk_revert(ops, rollback, NO);
        return NO;
    }
    return hex_shk_backup_remove(backup_path);
}

static NSString * hex_shk_copy_utf8(const uint8_t *bytes, uint64_t len, size_t max_len) {
    if (!bytes || len == 0 || len > max_len) return nil;
    if (memchr(bytes, 0, (size_t)len) != NULL) return nil;
    return [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding];
}

#ifndef HEX_SHK_TEST_ONLY
static const char *const kHexShkActivatePaths[2] = {
    "/System/Library/PrivateFrameworks/SystemAdministration.framework/Resources/activateSettings",
    "/System/Library/PrivateFrameworks/SystemAdministration.framework/Versions/A/Resources/activateSettings",
};

static const char * hex_shk_activate_path(void) {
    for (size_t i = 0; i < 2; i++) {
        struct stat st;
        if (stat(kHexShkActivatePaths[i], &st) == 0 && S_ISREG(st.st_mode) && (st.st_mode & 0111) != 0) {
            return kHexShkActivatePaths[i];
        }
    }
    return NULL;
}

static BOOL hex_shk_live_preflight(void *ctx) {
    (void)ctx;
    return hex_shk_activate_path() != NULL;
}

static BOOL hex_shk_live_read_all(void *ctx, NSDictionary<NSString *, id> * * out_dict) {
    (void)ctx;
    CFPropertyListRef raw = CFPreferencesCopyValue(
        CFSTR("AppleSymbolicHotKeys"),
        CFSTR("com.apple.symbolichotkeys"),
        kCFPreferencesCurrentUser,
        kCFPreferencesAnyHost
    );
    if (!raw) {
        *out_dict = nil;
        return YES;
    }
    id obj = CFBridgingRelease(raw);
    if (![obj isKindOfClass:[NSDictionary class]]) return NO;
    *out_dict = (NSDictionary<NSString *, id> *)obj;
    return YES;
}

static BOOL hex_shk_live_write_changes(void *ctx, NSDictionary<NSString *, id> *changes) {
    NSDictionary<NSString *, id> *existing = nil;
    if (!hex_shk_live_read_all(ctx, &existing)) return NO;
    NSMutableDictionary<NSString *, id> *next = existing
        ? [existing mutableCopy]
        : [NSMutableDictionary dictionary];
    for (NSString *key in changes) {
        id val = changes[key];
        if (val == [NSNull null]) {
            [next removeObjectForKey:key];
        } else {
            next[key] = val;
        }
    }
    CFPropertyListRef to_set = (next.count == 0) ? NULL : (__bridge CFPropertyListRef)next;
    CFPreferencesSetValue(
        CFSTR("AppleSymbolicHotKeys"),
        to_set,
        CFSTR("com.apple.symbolichotkeys"),
        kCFPreferencesCurrentUser,
        kCFPreferencesAnyHost
    );
    return CFPreferencesSynchronize(
        CFSTR("com.apple.symbolichotkeys"),
        kCFPreferencesCurrentUser,
        kCFPreferencesAnyHost
    ) != false;
}

static BOOL hex_shk_live_activate(void *ctx) {
    (void)ctx;
    const char *path = hex_shk_activate_path();
    if (!path) return NO;
    posix_spawn_file_actions_t fa;
    if (posix_spawn_file_actions_init(&fa) != 0) return NO;
    int rc = posix_spawn_file_actions_addopen(&fa, STDIN_FILENO, "/dev/null", O_RDONLY, 0);
    if (rc == 0) rc = posix_spawn_file_actions_addopen(&fa, STDOUT_FILENO, "/dev/null", O_WRONLY, 0);
    if (rc == 0) rc = posix_spawn_file_actions_addopen(&fa, STDERR_FILENO, "/dev/null", O_WRONLY, 0);
    pid_t pid = -1;
    char arg0[256];
    char arg1[] = "-u";
    if (rc == 0) {
        size_t plen = strlen(path);
        if (plen >= sizeof(arg0)) {
            rc = ENAMETOOLONG;
        } else {
            memcpy(arg0, path, plen + 1);
            char *argv[3] = { arg0, arg1, NULL };
            rc = posix_spawn(&pid, path, &fa, NULL, argv, environ);
        }
    }
    posix_spawn_file_actions_destroy(&fa);
    if (rc != 0 || pid <= 0) return NO;

    // Wait up to 5 seconds (200 * 25 ms) so a hung helper never stalls the UI forever.
    struct timespec ts = { 0, 25L * 1000L * 1000L };
    for (int i = 0; i < 200; i++) {
        int status = 0;
        pid_t w = waitpid(pid, &status, WNOHANG);
        if (w == pid) {
            return WIFEXITED(status) && WEXITSTATUS(status) == 0;
        }
        if (w < 0 && errno != EINTR) break;
        nanosleep(&ts, NULL);
    }
    (void)kill(pid, SIGKILL);
    int status = 0;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
    return NO;
}

static const HexShkOps kHexShkLiveOps = {
    .ctx = NULL,
    .preflight = hex_shk_live_preflight,
    .read_all = hex_shk_live_read_all,
    .write_changes = hex_shk_live_write_changes,
    .activate = hex_shk_live_activate,
};

uint64_t hex_mac_sym_hotkeys_available(void) {
    return hex_shk_activate_path() != NULL ? 1u : 0u;
}

uint64_t hex_mac_sym_hotkeys_replace(const uint8_t *backup_path, uint64_t backup_len,
                                     const uint8_t *hex_before, uint64_t hex_len) {
    @autoreleasepool {
        NSString *path = hex_shk_copy_utf8(backup_path, backup_len, 4096u);
        NSString *meta = hex_shk_copy_utf8(hex_before, hex_len, kHexShkMaxHexMetaBytes);
        if (!path || !meta) return 0u;
        return hex_shk_replace_with_ops(&kHexShkLiveOps, path, meta) ? 1u : 0u;
    }
}

uint64_t hex_mac_sym_hotkeys_read_backup(const uint8_t *backup_path, uint64_t backup_len,
                                         uint8_t *out_hex_before, uint64_t out_cap) {
    @autoreleasepool {
        if (!out_hex_before || out_cap == 0) return 0u;
        NSString *path = hex_shk_copy_utf8(backup_path, backup_len, 4096u);
        if (!path) return 0u;
        NSString *meta = nil;
        if (!hex_shk_backup_load(path, &meta, NULL) || !meta) return 0u;
        NSData *utf8 = [meta dataUsingEncoding:NSUTF8StringEncoding];
        if (!utf8 || utf8.length == 0 || utf8.length > out_cap) return 0u;
        memcpy(out_hex_before, utf8.bytes, utf8.length);
        return (uint64_t)utf8.length;
    }
}

uint64_t hex_mac_sym_hotkeys_restore(const uint8_t *backup_path, uint64_t backup_len) {
    @autoreleasepool {
        NSString *path = hex_shk_copy_utf8(backup_path, backup_len, 4096u);
        if (!path) return 0u;
        return hex_shk_restore_with_ops(&kHexShkLiveOps, path) ? 1u : 0u;
    }
}
#endif
