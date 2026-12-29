// The light on a glass island's rim: Live Words' own optics (shaders/hex_hud.metal) on a clear Metal layer.
//   - Put `layer` inside the glass, under what is written on it, and call `show:at:` once per frame in the same
//     transaction that moves the glass. Nothing is drawn while neither the light nor the glass has changed.
//   - `make` returns nil without a GPU or the shader. A surface then keeps a rim of its own, and with one of
//     these on it should draw no other.
//   - hex_glass_rim_motion.h moves the light. Main thread only.
#ifndef HEX_GLASS_RIM_H
#define HEX_GLASS_RIM_H

#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#include "hex_glass_rim_motion.h"

NS_ASSUME_NONNULL_BEGIN

@interface HexGlassRim : NSObject
@property (nonatomic, readonly) CAMetalLayer *layer;
@property (nonatomic, readonly) uint64_t drawn; // frames handed to the GPU so far
+ (nullable instancetype)make;
// Compiles the shader off the main thread, for a surface that is about to open.
+ (void)warm;
// Shows the light on glass whose top left corner is at `origin` in the layer's superlayer.
- (void)show:(HexGlassRimState)s at:(CGPoint)origin;
- (void)hide;
// Draws one frame into a BGRA8Unorm_sRGB texture and waits for it. For pictures and tests, without a screen.
- (BOOL)renderState:(HexGlassRimState)s intoTexture:(id<MTLTexture>)texture;
@end

// Compiles from `path` instead of the app's own hex_hud.metal. For tests: surfaces made earlier keep what they have.
void hex_glass_rim_set_shader_path(NSString *_Nullable path);

NS_ASSUME_NONNULL_END

#endif
