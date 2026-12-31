#import <assert.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>
#import <sys/stat.h>
#import <sys/xattr.h>
#import <unistd.h>

#import "screen_capture_mac.m"

CGImageRef hex_mac_picker_take_frozen_image(uint64_t mode, uint64_t display_id,
                                            CGRect rect, uint64_t scale_1x) {
    (void)mode;
    (void)display_id;
    (void)rect;
    (void)scale_1x;
    return NULL;
}

void hex_mac_picker_discard_frozen_images(void) {}

static BOOL data_contains_bytes(NSData *haystack, const void *needle, size_t needle_len) {
    if (!haystack || needle_len == 0 || haystack.length < needle_len) return NO;
    NSData *n = [NSData dataWithBytesNoCopy:(void *)needle length:needle_len freeWhenDone:NO];
    return [haystack rangeOfData:n options:0 range:NSMakeRange(0, haystack.length)].location != NSNotFound;
}

static CGImageRef make_p3_solid_image(size_t w, size_t h, uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    CGColorSpaceRef p3 = CGColorSpaceCreateWithName(kCGColorSpaceDisplayP3);
    assert(p3 != NULL);
    size_t stride = w * 4u;
    uint8_t *buf = (uint8_t *)calloc(h, stride);
    assert(buf != NULL);
    for (size_t i = 0; i < w * h; i++) {
        buf[i * 4u + 0u] = r;
        buf[i * 4u + 1u] = g;
        buf[i * 4u + 2u] = b;
        buf[i * 4u + 3u] = a;
    }
    CGContextRef ctx = CGBitmapContextCreate(buf, w, h, 8u, stride, p3,
                                             (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    assert(ctx != NULL);
    CGImageRef img = CGBitmapContextCreateImage(ctx);
    assert(img != NULL);
    CGContextRelease(ctx);
    CGColorSpaceRelease(p3);
    free(buf);
    return img;
}

static void assert_near_u8(uint8_t actual, uint8_t expected, int tol, const char *label) {
    int diff = abs((int)actual - (int)expected);
    if (diff > tol) {
        fprintf(stderr, "screen_capture_tests: %s expected %u (+/-%d), got %u\n",
                label, (unsigned)expected, tol, (unsigned)actual);
        abort();
    }
}

static void read_raw_pixel(CGImageRef img, size_t x, size_t y, uint8_t out_rgba[4]) {
    size_t bpp = CGImageGetBitsPerPixel(img);
    size_t bpc = CGImageGetBitsPerComponent(img);
    size_t bpr = CGImageGetBytesPerRow(img);
    assert(bpc == 8u && (bpp == 24u || bpp == 32u));
    CFDataRef raw = CGDataProviderCopyData(CGImageGetDataProvider(img));
    assert(raw != NULL);
    const uint8_t *bytes = CFDataGetBytePtr(raw);
    size_t step = bpp / 8u;
    size_t off = y * bpr + x * step;
    assert(off + step <= (size_t)CFDataGetLength(raw));
    out_rgba[0] = bytes[off + 0u];
    out_rgba[1] = bytes[off + 1u];
    out_rgba[2] = bytes[off + 2u];
    out_rgba[3] = (step == 4u) ? bytes[off + 3u] : 255u;
    CFRelease(raw);
}

static void assert_srgb_profile(NSData *encoded, CGImageRef *out_img, double expected_dpi) {
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)encoded, NULL);
    assert(src != NULL);
    CFDictionaryRef props_cf = CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
    assert(props_cf != NULL);
    NSDictionary *props = CFBridgingRelease(props_cf);
    NSString *profile = props[(__bridge NSString *)kCGImagePropertyProfileName];
    assert([profile isKindOfClass:[NSString class]]);
    assert([profile containsString:@"sRGB"]);
    NSNumber *dpi_w = props[(__bridge NSString *)kCGImagePropertyDPIWidth];
    assert(dpi_w != nil && fabs(dpi_w.doubleValue - expected_dpi) < 1.0);
    CGImageRef decoded = CGImageSourceCreateImageAtIndex(src, 0, NULL);
    assert(decoded != NULL);
    CGColorSpaceRef cs = CGImageGetColorSpace(decoded);
    assert(cs != NULL);
    CFDataRef icc = CGColorSpaceCopyICCData(cs);
    assert(icc != NULL && CFDataGetLength(icc) > 0);
    CFRelease(icc);
    CFRelease(src);
    *out_img = decoded;
}

static BOOL png_has_chunk(NSData *png, const char type[4]) {
    if (!png || png.length < 8u) return NO;
    const uint8_t *b = (const uint8_t *)png.bytes;
    size_t n = (size_t)png.length;
    size_t off = 8u;
    while (off + 12u <= n) {
        uint32_t clen = ((uint32_t)b[off] << 24) | ((uint32_t)b[off + 1u] << 16) |
                        ((uint32_t)b[off + 2u] << 8) | (uint32_t)b[off + 3u];
        if ((size_t)clen > n - off - 12u) return NO;
        if (memcmp(b + off + 4u, type, 4u) == 0) return YES;
        off += 12u + (size_t)clen;
    }
    return NO;
}

static void test_p3_to_srgb_png_and_icc(void) {
    // Matches Rust Hex's screenshot_converts_display_p3_to_srgb:
    // raw Display P3 [204, 102, 51, 255] -> sRGB [219, 94, 31, 255].
    CGImageRef p3 = make_p3_solid_image(2u, 2u, 204u, 102u, 51u, 255u);
    NSMutableData *png = [NSMutableData data];
    assert(hex_screen_encode_image(p3, NO, 0.9, png, 144.0));
    CGImageRelease(p3);
    assert(png.length > 0);
    assert(png_has_chunk(png, "iCCP"));
    assert(!png_has_chunk(png, "sRGB"));
    // Verify the embedded iCCP chunk's RFC 1950 zlib stream round-trips to the exact sRGB ICC bytes.
    {
        NSData *expected_icc = hex_screen_srgb_icc_data();
        assert(expected_icc.length > 0);
        const uint8_t *b = (const uint8_t *)png.bytes;
        size_t off = 8u;
        BOOL verified = NO;
        while (off + 12u <= png.length) {
            uint32_t clen = ((uint32_t)b[off] << 24) | ((uint32_t)b[off + 1u] << 16) |
                            ((uint32_t)b[off + 2u] << 8) | (uint32_t)b[off + 3u];
            if (memcmp(b + off + 4u, "iCCP", 4u) == 0) {
                const uint8_t *p = b + off + 8u;
                const uint8_t *nul = (const uint8_t *)memchr(p, 0, clen);
                assert(nul != NULL && (size_t)(nul - p) + 8u <= clen);
                assert(nul[1] == 0u && nul[2] == 0x78u && nul[3] == 0x9Cu);
                size_t raw_off = (size_t)(nul - p) + 4u;
                size_t raw_len = (size_t)clen - raw_off - 4u;
                NSData *raw = [NSData dataWithBytes:p + raw_off length:raw_len];
                NSError *derr = nil;
                NSData *decomp = [raw decompressedDataUsingAlgorithm:NSDataCompressionAlgorithmZlib error:&derr];
                assert(derr == nil && [decomp isEqualToData:expected_icc]);
                verified = YES;
                break;
            }
            off += 12u + (size_t)clen;
        }
        assert(verified);
    }

    CGImageRef decoded = NULL;
    assert_srgb_profile(png, &decoded, 144.0);
    uint8_t px[4] = { 0, 0, 0, 0 };
    read_raw_pixel(decoded, 0u, 0u, px);
    CGImageRelease(decoded);
    assert_near_u8(px[0], 219u, 3, "png R");
    assert_near_u8(px[1], 94u, 3, "png G");
    assert_near_u8(px[2], 31u, 3, "png B");
    assert_near_u8(px[3], 255u, 0, "png A");
}

static void test_png_preserves_alpha(void) {
    CGImageRef semi = make_p3_solid_image(2u, 2u, 102u, 51u, 25u, 128u);
    NSMutableData *png = [NSMutableData data];
    assert(hex_screen_encode_image(semi, NO, 0.9, png, 72.0));
    CGImageRelease(semi);
    CGImageRef decoded = NULL;
    assert_srgb_profile(png, &decoded, 72.0);
    CGImageAlphaInfo ai = CGImageGetAlphaInfo(decoded);
    assert(ai == kCGImageAlphaLast || ai == kCGImageAlphaPremultipliedLast);
    uint8_t px[4] = { 0, 0, 0, 0 };
    read_raw_pixel(decoded, 0u, 0u, px);
    CGImageRelease(decoded);
    assert_near_u8(px[3], 128u, 1, "png semi A");

    CGImageRef clear = make_p3_solid_image(2u, 2u, 0u, 0u, 0u, 0u);
    NSMutableData *clear_png = [NSMutableData data];
    assert(hex_screen_encode_image(clear, NO, 0.9, clear_png, 72.0));
    CGImageRelease(clear);
    CGImageRef dec_clear = NULL;
    assert_srgb_profile(clear_png, &dec_clear, 72.0);
    read_raw_pixel(dec_clear, 0u, 0u, px);
    CGImageRelease(dec_clear);
    assert_near_u8(px[3], 0u, 0, "png clear A");
}

static void test_p3_to_srgb_jpeg_and_white_flatten(void) {
    CGImageRef p3 = make_p3_solid_image(16u, 16u, 204u, 102u, 51u, 255u);
    NSMutableData *jpg = [NSMutableData data];
    assert(hex_screen_encode_image(p3, YES, 1.0, jpg, 144.0));
    CGImageRelease(p3);
    assert(jpg.length > 0);
    static const char kIccMarker[] = "ICC_PROFILE";
    assert(data_contains_bytes(jpg, kIccMarker, sizeof(kIccMarker)));
    NSData *expected_icc = hex_screen_srgb_icc_data();
    assert(expected_icc.length > 0 && data_contains_bytes(jpg, expected_icc.bytes, (size_t)expected_icc.length));

    CGImageRef decoded = NULL;
    assert_srgb_profile(jpg, &decoded, 144.0);
    uint8_t px[4] = { 0, 0, 0, 0 };
    read_raw_pixel(decoded, 8u, 8u, px);
    CGImageRelease(decoded);
    assert_near_u8(px[0], 219u, 6, "jpeg R");
    assert_near_u8(px[1], 94u, 6, "jpeg G");
    assert_near_u8(px[2], 31u, 6, "jpeg B");

    CGImageRef clear = make_p3_solid_image(16u, 16u, 0u, 0u, 0u, 0u);
    NSMutableData *white_jpg = [NSMutableData data];
    assert(hex_screen_encode_image(clear, YES, 1.0, white_jpg, 144.0));
    CGImageRelease(clear);
    CGImageRef dec_white = NULL;
    assert_srgb_profile(white_jpg, &dec_white, 144.0);
    read_raw_pixel(dec_white, 8u, 8u, px);
    CGImageRelease(dec_white);
    assert_near_u8(px[0], 255u, 2, "jpeg white R");
    assert_near_u8(px[1], 255u, 2, "jpeg white G");
    assert_near_u8(px[2], 255u, 2, "jpeg white B");
}

static void test_write_atomic_stamps_screen_capture_xattr_and_refuses_symlinks(void) {
    NSString *tmpl = [NSTemporaryDirectory() stringByAppendingPathComponent:@"bh-scap-XXXXXX"];
    char dir_buf[4096];
    assert([tmpl getFileSystemRepresentation:dir_buf maxLength:sizeof(dir_buf)]);
    assert(mkdtemp(dir_buf) != NULL);
    NSString *dir = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:dir_buf length:strlen(dir_buf)];

    CGImageRef p3 = make_p3_solid_image(2u, 2u, 204u, 102u, 51u, 255u);
    NSMutableData *png = [NSMutableData data];
    assert(hex_screen_encode_image(p3, NO, 0.9, png, 144.0));
    CGImageRelease(p3);

    NSString *shot = [dir stringByAppendingPathComponent:@"shot.png"];
    assert(hex_screen_write_atomic(shot, png));
    const char *shot_fs = shot.fileSystemRepresentation;
    struct stat st;
    assert(lstat(shot_fs, &st) == 0 && S_ISREG(st.st_mode));
    assert((st.st_mode & 0777) == 0600);

    uint8_t xbuf[256];
    ssize_t xn = getxattr(shot_fs, "com.apple.metadata:kMDItemIsScreenCapture", xbuf, sizeof(xbuf), 0, XATTR_NOFOLLOW);
    assert(xn >= 8);
    assert(memcmp(xbuf, "bplist00", 8u) == 0);
    NSData *xdata = [NSData dataWithBytes:xbuf length:(NSUInteger)xn];
    NSPropertyListFormat fmt = 0;
    NSError *err = nil;
    id obj = [NSPropertyListSerialization propertyListWithData:xdata options:NSPropertyListImmutable format:&fmt error:&err];
    assert(err == nil && fmt == NSPropertyListBinaryFormat_v1_0);
    assert(obj != nil && CFGetTypeID((__bridge CFTypeRef)obj) == CFBooleanGetTypeID());
    assert([(NSNumber *)obj boolValue] == YES);

    // Symlink targets must never be overwritten or stamped.
    NSString *target = [dir stringByAppendingPathComponent:@"target.png"];
    assert([@"keep" writeToFile:target atomically:NO encoding:NSUTF8StringEncoding error:&err]);
    NSString *link = [dir stringByAppendingPathComponent:@"link.png"];
    assert(symlink(target.fileSystemRepresentation, link.fileSystemRepresentation) == 0);
    assert(!hex_screen_write_atomic(link, png));
    hex_screen_stamp_capture_xattr(link.fileSystemRepresentation);
    errno = 0;
    assert(getxattr(target.fileSystemRepresentation, "com.apple.metadata:kMDItemIsScreenCapture",
                    xbuf, sizeof(xbuf), 0, XATTR_NOFOLLOW) == -1 && errno == ENOATTR);

    assert([[NSFileManager defaultManager] removeItemAtPath:dir error:&err]);
}

static void test_encode_rejects_null_inputs(void) {
    NSMutableData *out = [NSMutableData data];
    assert(!hex_screen_encode_image(NULL, NO, 0.9, out, 72.0));
    CGImageRef img = make_p3_solid_image(1u, 1u, 0u, 0u, 0u, 255u);
    assert(!hex_screen_encode_image(img, NO, 0.9, nil, 72.0));
    CGImageRelease(img);
}

static void test_frozen_crop_negative_origin_portrait_retina(void) {
    // Secondary 2x portrait display at global CG (2560, -911, 100, 200) -> 200x400 px.
    // Top half (CG y in [-911, -811)) is red; bottom half (CG y in [-811, -711)) is blue.
    size_t pw = 200u, ph = 400u, stride = pw * 4u;
    uint8_t *buf = (uint8_t *)calloc(ph, stride);
    assert(buf != NULL);
    for (size_t y = 0; y < ph; y++) {
        uint8_t r = (y < ph / 2u) ? 255u : 0u;
        uint8_t b = (y < ph / 2u) ? 0u : 255u;
        for (size_t x = 0; x < pw; x++) {
            size_t o = y * stride + x * 4u;
            buf[o + 0u] = r; buf[o + 1u] = 0u; buf[o + 2u] = b; buf[o + 3u] = 255u;
        }
    }
    CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(buf, pw, ph, 8u, stride, srgb,
                                             (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGImageRef sec = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    CGColorSpaceRelease(srgb);
    free(buf);
    assert(sec != NULL);

    CGImageRef main_img = make_p3_solid_image(20u, 20u, 0u, 255u, 0u, 255u);
    CGRect sec_bounds = CGRectMake(2560.0, -911.0, 100.0, 200.0);
    HexFrozenEntry entries[2] = {
        { 2u, main_img, CGRectMake(0.0, 0.0, 2560.0, 1440.0) },
        { 4u, sec, sec_bounds },
    };
    CGRect top_sel = CGRectMake(2570.0, -901.0, 40.0, 30.0);
    assert(hex_picker_select_frozen(entries, 2u, 2u, 4u, top_sel) == 1u);
    assert(hex_picker_select_frozen(entries, 2u, 2u, 0u, top_sel) == 1u);

    CGImageRef crop2x = hex_picker_crop_scale_image(CGImageRetain(sec), sec_bounds, 2u, top_sel, 0u);
    assert(crop2x != NULL && CGImageGetWidth(crop2x) == 80u && CGImageGetHeight(crop2x) == 60u);
    uint8_t px[4] = { 0, 0, 0, 0 };
    read_raw_pixel(crop2x, 10u, 10u, px);
    assert(px[0] == 255u && px[1] == 0u && px[2] == 0u && px[3] == 255u);
    CGImageRelease(crop2x);

    CGRect bot_sel = CGRectMake(2570.0, -780.0, 40.0, 30.0);
    CGImageRef crop1x = hex_picker_crop_scale_image(CGImageRetain(sec), sec_bounds, 2u, bot_sel, 1u);
    assert(crop1x != NULL && CGImageGetWidth(crop1x) == 40u && CGImageGetHeight(crop1x) == 30u);
    CGImageRelease(crop1x);

    CGImageRef crop_bot = hex_picker_crop_scale_image(CGImageRetain(sec), sec_bounds, 2u, bot_sel, 0u);
    assert(crop_bot != NULL);
    read_raw_pixel(crop_bot, 10u, 10u, px);
    assert(px[0] == 0u && px[1] == 0u && px[2] == 255u && px[3] == 255u);
    CGImageRelease(crop_bot);

    CGImageRelease(main_img);
    CGImageRelease(sec);
}

int main(void) {
    @autoreleasepool {
        test_p3_to_srgb_png_and_icc();
        test_png_preserves_alpha();
        test_p3_to_srgb_jpeg_and_white_flatten();
        test_write_atomic_stamps_screen_capture_xattr_and_refuses_symlinks();
        test_encode_rejects_null_inputs();
        test_frozen_crop_negative_origin_portrait_retina();
        printf("screen_capture_tests: ok\n");
    }
    return 0;
}
