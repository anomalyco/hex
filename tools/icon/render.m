#import "canvas_internal.h"
#import <AppKit/AppKit.h>

int main(void) {
    @autoreleasepool {
        NSData *src = [NSData dataWithContentsOfFile:@"BloodHex.metal"];
        char err[2048] = {0};
        uint32_t handle = bm_custom_compile_msl(src.bytes, src.length, "blood_hex", err, sizeof err);
        if (!handle) { fprintf(stderr, "%s\n", err); return 1; }
        for (int size = 16; size <= 1024; size *= 2) {
            const int n = size * size * 4;
            NSMutableData *data = [NSMutableData dataWithLength:n];
            if (!bm_custom_dispatch_custom(data.mutableBytes, n, size, size, 1, handle,
                                           0, 0, size, size, 0, 1, NULL, 0)) return 2;
            NSBitmapImageRep *im = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                pixelsWide:size pixelsHigh:size bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES
                isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:4*size bitsPerPixel:32];
            uint8_t *pixels = im.bitmapData;
            const uint8_t *in = data.bytes;
            for (int i = 0; i < n; i += 4) {
                pixels[i] = in[i+2]; pixels[i+1] = in[i+1]; pixels[i+2] = in[i]; pixels[i+3] = in[i+3];
            }
            NSString *path = [NSString stringWithFormat:@"out/mark-%d.png", size];
            if (![[im representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:path atomically:YES]) return 3;
        }
    }
    return 0;
}
