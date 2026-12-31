#import "hex_glass_rim.h"
#import "hex_glass_kit.h"

// ---- Shader: everything above HEX_HUD_QUADS in hex_hud.metal, between these two ----
static NSString *const RIM_HEAD = @"#include <metal_stdlib>\nusing namespace metal;\n";
static NSString *const RIM_CUT = @"// === HEX_HUD_QUADS ===";
static NSString *const RIM_TAIL = @R"MSL(
struct RimState { // HexGlassRimState
    float width, height, radius, dpp, sanguine_w, strength, zoom, voice, pulse, phase, dock_t, sent_w, sent_voice;
    float amber_w, reach_from, reach_to;
};
struct RimVOut { float4 pos [[position]]; };

vertex RimVOut rim_vs(uint i [[vertex_id]]) {
    return { float4(i == 1 ? 3.f : -1.f, i == 2 ? 3.f : -1.f, 0.f, 1.f) };
}

// The optics are written for a pill. A tall sheet is the same pill with its middle pulled apart: near either lip
// `y` runs as it does on the pill, and it eases to the midline along the straight sides, with no kink where the
// corner ends. With nothing pulled apart this is exactly the pill.
static inline float fold_y(float y, float half_h, float radius) {
    float from_lip = max(half_h - abs(y), 0.f);
    float open = smoothstep(0.f, 1.2f, half_h / radius - 1.f);
    float tall = radius * exp(-from_lip / radius) * (1.f - exp(-3.f * abs(y) / radius));
    return sign(y) * mix(min(abs(y), radius), tall, open);
}

fragment float4 rim_fs(RimVOut in [[stage_in]], constant RimState &u [[buffer(0)]]) {
    float2 half_sz = max(.5f * float2(u.width, u.height), 1.f);
    float radius = clamp(u.radius, 1.f, min(half_sz.x, half_sz.y));
    float2 p = in.pos.xy / u.dpp - half_sz;
    float2 k = abs(p) - half_sz + radius;
    float d = length(max(k, 0.f)) + min(max(k.x, k.y), 0.f) - radius;
    float aa = .75f / u.dpp;
    float coverage = saturate(.5f - d / (2.f * aa));
    if (coverage <= 0.f) return 0.f;

    float2 at = float2(p.x, fold_y(p.y, half_sz.y, radius));
    float2 pill = float2(half_sz.x, radius);
    float reach = 1.f;
    if (u.reach_to > u.reach_from) {
        float open = smoothstep(.1f, 1.2f, half_sz.y / radius - 1.f);
        reach = mix(1.f, 1.f - smoothstep(u.reach_from, u.reach_to, p.y + half_sz.y), open);
    }
    float heat = u.sanguine_w * reach;
    float amber = u.amber_w * reach;
    float left = 1.f - smoothstep(radius - half_sz.x, radius - half_sz.x + 64.f, p.x);
    float cool = (1.f - heat) * (1.f - .62f * amber * left);
    float4 light = 0.f;
    if (heat > 0.f) {
        light += orb_wrap_optics(at, pill, -d, aa, 49, u.voice, u.pulse, u.phase, u.dock_t, u.zoom, 0.f, true)
               * heat * u.strength;
    }
    if (cool > 0.f) {
        light += liquid_glass_rim(at, pill, -d, aa, 15, 0.f, 0.f, 0.f, 0.f, 1.f, 0.f) * cool;
    }
    if (amber > 0.f) {
        float4 glow = orb_wrap_optics(at, pill, -d, aa, 27, .34f, .10f, 0.f, 1.f, 1.f, 0.f, true);
        light += float4(glow.rgb * float3(1.f, .46f, .07f), .8f * glow.a) * amber * 1.1f;
    }
    if (u.sent_w > 0.f) {
        float4 kiss = orb_wrap_optics(at, pill, -d, aa, 27, u.sent_voice, u.sent_voice, 0.f, 1.f, u.zoom, 0.f, true);
        light += float4(kiss.rgb * float3(.13f, .92f, .42f), .8f * kiss.a) * u.sent_w;
    }

    // As hex_hud() ends: premultiplied linear light with dither, and enough alpha to carry it once it is encoded.
    float noise = (fract(52.9829189f * fract(dot(in.pos.xy, float2(.06711056f, .00583715f)))) - .5f) / 255.f;
    float3 rgb = saturate(light.rgb + noise * (.06f + sqrt(saturate(light.rgb)))) * coverage;
    float peak = max(rgb.r, max(rgb.g, rgb.b));
    peak = peak <= .0031308f ? peak * 12.92f : 1.055f * pow(peak, 1.f / 2.4f) - .055f;
    if (peak < .5f / 255.f) {
        rgb = 0.f;
        peak = 0.f;
    }
    return float4(rgb, max(saturate(light.a) * coverage, peak));
}
)MSL";
_Static_assert(sizeof(HexGlassRimState) == 16 * sizeof(float), "RimState in the shader has the same fields");

// ---- One device, queue and pipeline for the whole process ----
@interface HexGlassRimGPU : NSObject {
@public
    id<MTLDevice> device;
    id<MTLCommandQueue> queue;
    id<MTLRenderPipelineState> pipeline;
}
@end
@implementation HexGlassRimGPU
- (nullable instancetype)initWithShader:(NSString *)path {
    self = [super init];
    if (!self) return nil;
    NSError *err = nil;
    NSString *hud = path ? [NSString stringWithContentsOfFile:path encoding:NSUTF8StringEncoding error:&err] : nil;
    NSRange cut = hud ? [hud rangeOfString:RIM_CUT] : NSMakeRange(NSNotFound, 0);
    if (cut.location == NSNotFound) return nil;
    device = MTLCreateSystemDefaultDevice();
    MTLCompileOptions *opts = [[MTLCompileOptions alloc] init];
    opts.mathMode = MTLMathModeSafe; // as the HUD's own library is
    NSString *source = [NSString stringWithFormat:@"%@%@%@", RIM_HEAD, [hud substringToIndex:cut.location], RIM_TAIL];
    id<MTLLibrary> lib = [device newLibraryWithSource:source options:opts error:&err];
    MTLRenderPipelineDescriptor *d = [[MTLRenderPipelineDescriptor alloc] init];
    d.vertexFunction = [lib newFunctionWithName:@"rim_vs"];
    d.fragmentFunction = [lib newFunctionWithName:@"rim_fs"];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm_sRGB;
    if (lib) pipeline = [device newRenderPipelineStateWithDescriptor:d error:&err];
    queue = [device newCommandQueue];
    if (pipeline && queue) return self;
    if (device) NSLog(@"hex: glass rim shader failed: %@", err.localizedDescription);
    return nil;
}
@end

static NSString *g_rim_path;     // guarded, like the two below, by HexGlassRimGPU
static HexGlassRimGPU *g_rim_gpu;
static BOOL g_rim_tried;         // it is only ever tried once
static HexGlassRimGPU *rim_gpu(void) {
    @synchronized (HexGlassRimGPU.class) {
        if (!g_rim_tried) {
            g_rim_tried = YES;
            g_rim_gpu = [[HexGlassRimGPU alloc] initWithShader:g_rim_path ?: [NSBundle.mainBundle pathForResource:@"hex_hud" ofType:@"metal"]];
        }
        return g_rim_gpu;
    }
}
void hex_glass_rim_set_shader_path(NSString *path) {
    @synchronized (HexGlassRimGPU.class) {
        g_rim_path = [path copy];
        g_rim_gpu = nil;
        g_rim_tried = NO;
    }
}

// Walls that spring change size every frame. The layer grows in steps, so its drawables are rarely made anew.
static const CGFloat RIM_STEP = 128.0, RIM_MOST = 8192.0;
static CGFloat rim_room(CGFloat px) { return ceil(px / RIM_STEP) * RIM_STEP; }

@implementation HexGlassRim {
    HexGlassRimGPU *_gpu;
    HexGlassRimState _shown;
    BOOL _fresh; // `_shown` is what is on the layer
}
+ (instancetype)make {
    HexGlassRimGPU *gpu = rim_gpu();
    return gpu ? [[self alloc] initWithGPU:gpu] : nil;
}
+ (void)warm {
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{ (void)rim_gpu(); });
}
- (instancetype)initWithGPU:(HexGlassRimGPU *)gpu {
    self = [super init];
    if (!self) return nil;
    _gpu = gpu;
    _layer = hg_still([CAMetalLayer layer]);
    _layer.device = gpu->device;
    _layer.pixelFormat = MTLPixelFormatBGRA8Unorm_sRGB;
    CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    _layer.colorspace = srgb;
    CGColorSpaceRelease(srgb);
    _layer.opaque = NO;
    _layer.framebufferOnly = YES;
    _layer.presentsWithTransaction = YES; // each frame lands with the glass it was drawn for
    _layer.anchorPoint = CGPointZero;
    _layer.hidden = YES;
    return self;
}
- (void)dealloc { [_layer removeFromSuperlayer]; }

- (void)hide {
    if (!_layer.hidden) _layer.hidden = YES;
}
- (void)show:(HexGlassRimState)s at:(CGPoint)origin {
    CALayer *host = _layer.superlayer;
    CGFloat w = rim_room(s.width * s.dpp), h = rim_room(s.height * s.dpp);
    if (!host || !(s.width >= 2.0f && s.height >= 2.0f && s.dpp > 0.0f && w <= RIM_MOST && h <= RIM_MOST)) {
        [self hide];
        return;
    }
    CGSize room = CGSizeMake(w, h);
    if (!CGSizeEqualToSize(_layer.drawableSize, room)) {
        _layer.drawableSize = room;
        _fresh = NO;
    }
    if (_layer.contentsScale != s.dpp) _layer.contentsScale = s.dpp;
    // A picture hangs from its top edge, which is only where y starts in a flipped layer.
    CGFloat over = host.contentsAreFlipped ? 0.0 : h / s.dpp - s.height;
    _layer.bounds = CGRectMake(0.0, 0.0, w / s.dpp, h / s.dpp);
    _layer.position = CGPointMake(origin.x, origin.y - over);
    if (!_fresh || memcmp(&_shown, &s, sizeof s) != 0) {
        id<CAMetalDrawable> drawable = [_layer nextDrawable];
        id<MTLCommandBuffer> cmd = drawable ? [self encode:s into:drawable.texture] : nil;
        if (cmd) {
            [cmd commit];
            [cmd waitUntilScheduled];
            [drawable present];
            _shown = s;
            _fresh = YES;
        }
    }
    if (_layer.hidden) _layer.hidden = NO;
}
- (nullable id<MTLCommandBuffer>)encode:(HexGlassRimState)s into:(id<MTLTexture>)texture {
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = texture;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].clearColor = MTLClearColorMake(0.0, 0.0, 0.0, 0.0);
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLCommandBuffer> cmd = [_gpu->queue commandBuffer];
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:pass];
    if (!enc) return nil;
    NSUInteger w = MIN(texture.width, (NSUInteger)ceil(s.width * s.dpp)), h = MIN(texture.height, (NSUInteger)ceil(s.height * s.dpp));
    [enc setScissorRect:(MTLScissorRect){ 0, 0, w, h }];
    [enc setRenderPipelineState:_gpu->pipeline];
    [enc setFragmentBytes:&s length:sizeof s atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
    _drawn++;
    return cmd;
}
- (BOOL)renderState:(HexGlassRimState)s intoTexture:(id<MTLTexture>)texture {
    id<MTLCommandBuffer> cmd = [self encode:s into:texture];
    [cmd commit];
    [cmd waitUntilCompleted];
    return cmd.status == MTLCommandBufferStatusCompleted;
}
@end
