#import "hex_host.h"
#import <Foundation/Foundation.h>
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static uint64_t is_rep(const char *s) {
    return hex_mac_bundle_replaceable((const uint8_t *)s, strlen(s));
}

int main(void) {
    @autoreleasepool {
        char tmpl[] = "/tmp/hex-upd-test-XXXXXX";
        assert(mkdtemp(tmpl) != NULL);
        char app[1024];
        snprintf(app, sizeof(app), "%s/Hex.app", tmpl);
        assert(mkdir(app, 0755) == 0);
        assert(is_rep(app) == 1u);

        char missing[1024];
        snprintf(missing, sizeof(missing), "%s/Missing.app", tmpl);
        assert(is_rep(missing) == 0u);

        char regfile[1024];
        snprintf(regfile, sizeof(regfile), "%s/File.app", tmpl);
        FILE *f = fopen(regfile, "wb");
        assert(f != NULL);
        fclose(f);
        assert(is_rep(regfile) == 0u);

        char sym[1024];
        snprintf(sym, sizeof(sym), "%s/Link.app", tmpl);
        assert(symlink(app, sym) == 0);
        assert(is_rep(sym) == 0u);

        assert(is_rep("Hex.app") == 0u);
        assert(is_rep("/tmp/not-an-app") == 0u);
        assert(is_rep("/.app") == 0u);
        assert(is_rep("/System/Applications/Safari.app") == 0u);

        // Relaunch helper strictly rejects invalid paths without spawning anything.
        assert(hex_mac_relaunch_bundle(NULL, 0) == 0u);
        assert(hex_mac_relaunch_bundle((const uint8_t *)"", 0) == 0u);
        assert(hex_mac_relaunch_bundle((const uint8_t *)"Hex.app", 7) == 0u);
        assert(hex_mac_relaunch_bundle((const uint8_t *)"/tmp/not-an-app", 15) == 0u);
        assert(hex_mac_relaunch_bundle((const uint8_t *)"/tmp/a\0b.app", 12) == 0u);

        [[NSFileManager defaultManager] removeItemAtPath:[NSString stringWithUTF8String:tmpl] error:nil];
        printf("ok: updater bundle host checks (ASan + UBSan)\n");
    }
    return 0;
}
