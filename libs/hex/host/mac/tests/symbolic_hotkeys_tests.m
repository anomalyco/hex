// Pure/temp-only unit tests for macOS symbolicHotKeys backup, replace, rollback, and restore.
// Compiled with -DHEX_SHK_TEST_ONLY so CFPreferences and activateSettings are completely
// excluded from this binary — the host Mac's com.apple.symbolichotkeys is never touched.

#define HEX_SHK_TEST_ONLY 1
#import "../symbolic_hotkeys_mac.m"
#include <assert.h>
#include <stdio.h>

@interface FakeShkStore : NSObject {
@public
    NSMutableDictionary<NSString *, id> *dict;
    BOOL preflight_ok;
    BOOL fail_read;
    int fail_write_on_call; // 1-based; 0 = never
    int drop_write_on_call; // simulates verify mismatch (returns YES without writing)
    BOOL fail_activate;
    int preflight_calls;
    int write_calls;
    int activate_calls;
}
@end

@implementation FakeShkStore
- (instancetype)init {
    if ((self = [super init])) {
        dict = [NSMutableDictionary dictionary];
        preflight_ok = YES;
    }
    return self;
}
@end

static BOOL fake_preflight(void *ctx) {
    FakeShkStore *s = (__bridge FakeShkStore *)ctx;
    s->preflight_calls++;
    return s->preflight_ok;
}

static BOOL fake_read_all(void *ctx, NSDictionary<NSString *, id> * * out_dict) {
    FakeShkStore *s = (__bridge FakeShkStore *)ctx;
    if (s->fail_read) return NO;
    *out_dict = [s->dict copy];
    return YES;
}

static BOOL fake_write_changes(void *ctx, NSDictionary<NSString *, id> *changes) {
    FakeShkStore *s = (__bridge FakeShkStore *)ctx;
    s->write_calls++;
    if (s->fail_write_on_call > 0 && s->write_calls == s->fail_write_on_call) return NO;
    if (s->drop_write_on_call > 0 && s->write_calls == s->drop_write_on_call) return YES;
    for (NSString *k in changes) {
        id v = changes[k];
        if (v == [NSNull null]) [s->dict removeObjectForKey:k];
        else s->dict[k] = [v copy];
    }
    return YES;
}

static BOOL fake_activate(void *ctx) {
    FakeShkStore *s = (__bridge FakeShkStore *)ctx;
    s->activate_calls++;
    return !s->fail_activate;
}

static HexShkOps make_ops(FakeShkStore *s) {
    HexShkOps ops = {
        .ctx = (__bridge void *)s,
        .preflight = fake_preflight,
        .read_all = fake_read_all,
        .write_changes = fake_write_changes,
        .activate = fake_activate,
    };
    return ops;
}

static NSDictionary *make_entry(BOOL enabled, int ascii, int kc, uint64_t mods) {
    return @{
        @"enabled": @(enabled),
        @"value": @{
            @"parameters": @[ @(ascii), @(kc), @(mods) ],
            @"type": @"standard",
        },
    };
}

static NSString *make_temp_dir(void) {
    NSString *tmpl = [NSTemporaryDirectory() stringByAppendingPathComponent:@"hex-shk-test-XXXXXX"];
    char buf[1024];
    assert([tmpl getFileSystemRepresentation:buf maxLength:sizeof(buf)]);
    char *created = mkdtemp(buf);
    assert(created != NULL);
    return [[NSFileManager defaultManager] stringWithFileSystemRepresentation:created length:strlen(created)];
}

static void test_entry_matching(void) {
    uint64_t cs = kHexShkCommand | kHexShkShift;
    BOOL m = NO;
    assert(hex_shk_entry_matches_target(28u, nil, &m) && m);
    assert(hex_shk_entry_matches_target(28u, make_entry(YES, 51, 20, cs), &m) && m);
    assert(hex_shk_entry_matches_target(30u, make_entry(YES, 52, 21, cs), &m) && m);
    assert(hex_shk_entry_matches_target(184u, make_entry(YES, 53, 23, cs), &m) && m);
    assert(hex_shk_entry_matches_target(30u, make_entry(NO, 52, 21, cs), &m) && !m);
    assert(hex_shk_entry_matches_target(30u, @{ @"enabled": @0 }, &m) && !m);
    assert(hex_shk_entry_matches_target(30u, @{ @"enabled": @1 }, &m) && m);
    // Custom keycode or extra modifier (Ctrl+Shift+Cmd+4) must not match.
    assert(hex_shk_entry_matches_target(30u, make_entry(YES, 57, 25, cs), &m) && !m);
    assert(hex_shk_entry_matches_target(30u, make_entry(YES, 52, 21, cs | kHexShkControl), &m) && !m);
    // Unknown ID or malformed entries rejected.
    assert(!hex_shk_entry_matches_target(29u, nil, &m));
    assert(!hex_shk_entry_matches_target(28u, @"bad", &m));
    assert(!hex_shk_entry_matches_target(28u, @{ @"enabled": @"yes" }, &m));
    assert(!hex_shk_entry_matches_target(28u, @{ @"value": @{ @"parameters": @[ @51, @20 ] } }, &m));
    assert(!hex_shk_entry_matches_target(28u, @{ @"value": @{ @"parameters": @[ @51, @YES, @(cs) ] } }, &m));
    assert(!hex_shk_entry_matches_target(28u, @{ @"value": @{ @"parameters": @[ @51, @(-1), @(cs) ] } }, &m));
}

static void test_replace_restore_and_preserve_edits(NSString *dir) {
    uint64_t cs = kHexShkCommand | kHexShkShift;
    uint64_t ccs = cs | kHexShkControl;
    FakeShkStore *s = [[FakeShkStore alloc] init];
    // 28 absent (implicit default), 30 enabled default with extra field, 184 enabled default,
    // 29 & 31 clipboard entries untouched.
    NSDictionary *orig30 = @{
        @"enabled": @YES,
        @"extra": @"keep-me",
        @"value": @{ @"parameters": @[ @52, @21, @(cs) ], @"type": @"standard" },
    };
    NSDictionary *orig184 = make_entry(YES, 53, 23, cs);
    NSDictionary *clip29 = make_entry(YES, 51, 20, ccs);
    NSDictionary *clip31 = make_entry(YES, 52, 21, ccs);
    s->dict[@"30"] = orig30;
    s->dict[@"184"] = orig184;
    s->dict[@"29"] = clip29;
    s->dict[@"31"] = clip31;

    HexShkOps ops = make_ops(s);
    NSString *bp = [dir stringByAppendingPathComponent:@"backup.plist"];
    NSString *meta = @"custom:tap:ctrl+opt+cmd+1\tnone\tcustom:tap:ctrl+opt+cmd+5";
    assert(hex_shk_replace_with_ops(&ops, bp, meta));
    assert(s->preflight_calls == 1 && s->activate_calls == 1);
    assert([s->dict[@"28"] isEqual:@{ @"enabled": @NO }]);
    assert([s->dict[@"30"][@"enabled"] boolValue] == NO);
    assert([s->dict[@"30"][@"extra"] isEqualToString:@"keep-me"]);
    assert([s->dict[@"184"][@"enabled"] boolValue] == NO);
    assert([s->dict[@"29"] isEqual:clip29]);
    assert([s->dict[@"31"] isEqual:clip31]);

    // Backup is owner-only 0600 and refuses overwrite.
    struct stat st;
    assert(lstat(bp.fileSystemRepresentation, &st) == 0);
    assert(S_ISREG(st.st_mode) && (st.st_mode & 0777) == 0600);
    assert(!hex_shk_replace_with_ops(&ops, bp, meta));

    NSString *loaded_meta = nil;
    assert(hex_shk_backup_load(bp, &loaded_meta, NULL));
    assert([loaded_meta isEqualToString:meta]);

    // User customizes 184 after setup; restore must leave 184 alone while restoring 28 (absent) and 30.
    NSDictionary *user184 = make_entry(YES, 57, 25, cs | kHexShkOption);
    s->dict[@"184"] = user184;
    assert(hex_shk_restore_with_ops(&ops, bp));
    assert(s->dict[@"28"] == nil);
    assert([s->dict[@"30"] isEqual:orig30]);
    assert([s->dict[@"184"] isEqual:user184]);
    assert([s->dict[@"29"] isEqual:clip29]);
    assert(!hex_shk_backup_exists(bp));
}

static void test_custom_and_disabled_skipped(NSString *dir) {
    uint64_t cs = kHexShkCommand | kHexShkShift;
    FakeShkStore *s = [[FakeShkStore alloc] init];
    s->dict[@"28"] = make_entry(NO, 51, 20, cs);
    s->dict[@"30"] = make_entry(YES, 57, 25, cs);
    s->dict[@"184"] = make_entry(NO, 53, 23, cs);
    s->preflight_ok = NO; // Must not be needed when zero OS entries change.
    HexShkOps ops = make_ops(s);
    NSString *bp = [dir stringByAppendingPathComponent:@"noop.plist"];
    assert(hex_shk_replace_with_ops(&ops, bp, @"none\tnone\tnone"));
    assert(s->preflight_calls == 0 && s->write_calls == 0 && s->activate_calls == 0);
    assert(hex_shk_restore_with_ops(&ops, bp));
    assert(s->write_calls == 0 && s->activate_calls == 0);
    assert(!hex_shk_backup_exists(bp));
}

static void test_failures_rollback_and_permissions(NSString *dir) {
    // Preflight failure writes nothing.
    FakeShkStore *s1 = [[FakeShkStore alloc] init];
    s1->preflight_ok = NO;
    HexShkOps ops1 = make_ops(s1);
    NSString *bp1 = [dir stringByAppendingPathComponent:@"pf.plist"];
    assert(!hex_shk_replace_with_ops(&ops1, bp1, @"none\tnone\tnone"));
    assert(!hex_shk_backup_exists(bp1) && s1->write_calls == 0);

    // Activate failure rolls back and removes backup.
    FakeShkStore *s2 = [[FakeShkStore alloc] init];
    s2->fail_activate = YES;
    HexShkOps ops2 = make_ops(s2);
    NSString *bp2 = [dir stringByAppendingPathComponent:@"act.plist"];
    assert(!hex_shk_replace_with_ops(&ops2, bp2, @"none\tnone\tnone"));
    assert(s2->dict.count == 0);
    assert(!hex_shk_backup_exists(bp2));

    // Verify mismatch rolls back and removes backup.
    FakeShkStore *s3 = [[FakeShkStore alloc] init];
    s3->drop_write_on_call = 1;
    HexShkOps ops3 = make_ops(s3);
    NSString *bp3 = [dir stringByAppendingPathComponent:@"ver.plist"];
    assert(!hex_shk_replace_with_ops(&ops3, bp3, @"none\tnone\tnone"));
    assert(!hex_shk_backup_exists(bp3));

    // Restore failure rolls back and KEEPS backup.
    FakeShkStore *s4 = [[FakeShkStore alloc] init];
    HexShkOps ops4 = make_ops(s4);
    NSString *bp4 = [dir stringByAppendingPathComponent:@"resfail.plist"];
    assert(hex_shk_replace_with_ops(&ops4, bp4, @"none\tnone\tnone"));
    s4->fail_activate = YES;
    assert(!hex_shk_restore_with_ops(&ops4, bp4));
    assert(hex_shk_backup_exists(bp4));
    assert([s4->dict[@"28"] isEqual:@{ @"enabled": @NO }]);

    // Non-owner-only backup (0644) and symlink are rejected on load.
    assert(chmod(bp4.fileSystemRepresentation, 0644) == 0);
    assert(!hex_shk_backup_load(bp4, NULL, NULL));
    assert(chmod(bp4.fileSystemRepresentation, 0600) == 0);
    NSString *linkp = [dir stringByAppendingPathComponent:@"link.plist"];
    assert(symlink(bp4.fileSystemRepresentation, linkp.fileSystemRepresentation) == 0);
    assert(hex_shk_backup_exists(linkp));
    assert(!hex_shk_backup_load(linkp, NULL, NULL));
    assert(!hex_shk_replace_with_ops(&ops4, linkp, @"none\tnone\tnone"));

    // Tampered backup dicts rejected.
    assert(!hex_shk_validate_backup(@{ @"version": @2, @"hex_before": @"a", @"os": @[] }, NULL, NULL));
    assert(!hex_shk_validate_backup(@{
        @"version": @1, @"hex_before": @"a",
        @"os": @[ @{ @"id": @29, @"present": @NO } ],
    }, NULL, NULL));
    assert(!hex_shk_validate_backup(@{
        @"version": @1, @"hex_before": @"a",
        @"os": @[ @{ @"id": @28, @"present": @NO }, @{ @"id": @28, @"present": @NO } ],
    }, NULL, NULL));

    // UTF-8 helper rejects NULL, empty, interior NUL, oversized.
    const uint8_t nul_bytes[3] = { 'a', 0, 'b' };
    assert(hex_shk_copy_utf8(NULL, 1, 16) == nil);
    assert(hex_shk_copy_utf8(nul_bytes, 0, 16) == nil);
    assert(hex_shk_copy_utf8(nul_bytes, 3, 16) == nil);
    assert(hex_shk_copy_utf8((const uint8_t *)"abcd", 4, 3) == nil);
    assert([hex_shk_copy_utf8((const uint8_t *)"abc", 3, 3) isEqualToString:@"abc"]);
}

int main(void) {
    @autoreleasepool {
        NSString *dir = make_temp_dir();
        test_entry_matching();
        test_replace_restore_and_preserve_edits(dir);
        test_custom_and_disabled_skipped(dir);
        test_failures_rollback_and_permissions(dir);
        [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
        printf("symbolic_hotkeys_tests: ok\n");
    }
    return 0;
}
