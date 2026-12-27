// Custom Metal icon shader. Orthographic view of two polished garnet rails
// and a rose-cut center stone on an obsidian tile. Coordinates in icon widths.
#include <metal_stdlib>
using namespace metal;
struct BmCustomUni {
    uint w, h, x0, y0, rw, rh, stride;
    float scale, time_s, alpha, rx, ry, rw_pt, rh_pt, params[16], zoom;
};

float sq(float x) { return x*x; }
float glow(float x) { return exp(-x*x); }
float light(float3 p, float3 pos, float width) {
    return exp(-dot(p-pos, p-pos)/sq(width));
}
float smooth_max(float a, float b, float k) {
    return max(a,b)+.25f*k*sq(max(0.f,1.f-abs(a-b)/k));
}
float hexagon(float2 p) {
    float2 q=p*float2(.5f,.8660254f);
    return smooth_max(abs(p.x),smooth_max(abs(q.x+q.y),abs(q.x-q.y),.021f),.021f);
}
float2 outward(float2 p) {
    const float2 e=float2(.0002f,0.f);
    return normalize(float2(hexagon(p+e)-hexagon(p-e),hexagon(p+e.yx)-hexagon(p-e.yx))+.000001f);
}
float tile(float2 p) {
    float2 q=abs(p)-.158f;
    float2 r=pow(max(0.f,q),float2(2.52f));
    return pow(r.x+r.y,1.f/2.52f)+min(0.f,max(q.x,q.y))-.244f;
}
float3 studio(float3 ray,float2 p) {
    // Long diffusers reflected across the bevel. Their finite size leaves
    // room for the dark side of the room to appear between highlights.
    float3 r=ray+float3(p*.83f,0.f);
    float key=light(r,float3(-.40f,-.72f,.58f),.47f);
    float strip=glow((r.y+.68f+.26f*r.x)/.112f)*glow((r.x+.42f)/.88f)*smoothstep(-.21f,.59f,r.z);
    float kick=light(r,float3(.78f,.36f,.46f),.31f);
    float edge=glow((r.x+.97f)/.12f)*glow((r.y+.32f)/.52f);
    return float3(1.f,.986f,.965f)*(.74f*key+.68f*strip+.64f*edge)
        + float3(.82f,.91f,1.f)*kick + float3(1.f,.48f,.46f)*light(r,float3(.1f,.90f,-.1f),.29f);
}
float3 rail(float2 p, float dist, float radius, float2 dir, float index) {
    float t=clamp(dist/radius,-1.f,1.f);
    // Rounded shoulders and a broad, shallow crown ground across the front.
    float tilt=sign(t)*mix(abs(t)*.41f,pow(abs(t),3.15f),.74f);
    float3 n=float3(dir*tilt,sqrt(max(0.f,1.f-tilt*tilt)));
    float3 ray=reflect(float3(0,0,-1),n);
    float3 key=normalize(float3(-.46f,-.78f,.65f));
    float side=dot(n,key);
    float angle=atan2(p.y,p.x);
    float fire=.5f+.5f*cos(3.f*angle+.44f+index*1.82f);
    float cut=.5f+.5f*cos(6.f*angle+.16f);
    float top=clamp(.48f-p.y*1.7f-p.x*.63f,0.f,1.f);
    float crown=glow((t+.26f)/.88f);
    float3 ruby=mix(float3(.32f,.002f,.052f),float3(.97f,.026f,.135f),.22f+.78f*fire);
    float3 c=ruby*(.61f+.30f*crown+.19f*side+.15f*cut);
    c+=float3(.20f,.058f,.047f)*glow((abs(t)-.67f)/.18f)*(.21f+.79f*fire);
    c+=float3(.28f,.19f,.20f)*top*glow((t+.07f)/.5f);
    // A dark internal reflection follows the far wall inside each rail.
    c*=1.f-(.14f+.28f*fire)*glow((t-.46f)/.26f);
    c+=float3(.34f,.044f,.014f)*glow((t-.72f)/.14f);
    c+=studio(ray,p)*(.71f+.27f*top);
    c+=float3(1.f,.82f,.73f)*glow((abs(t)-.91f)/.058f)*(.14f+.35f*fire);
    c*=1.f-.44f*smoothstep(.93f,1.f,abs(t));
    return c;
}
float3 gem(float2 p,float d,float2 norm) {
    float2 q=p/.077f;
    float caustic=glow((q.y-.68f+.24f*q.x)/.38f);
    float edge=smoothstep(.045f,.073f,d);
    float3 n=normalize(float3(.44f*q+.72f*edge*norm,1.f));
    float3 r=reflect(float3(0,0,-1),n);
    float3 c=mix(float3(.55f,.006f,.105f),float3(1.f,.065f,.16f),.48f+.39f*q.y);
    c+=float3(.44f,.19f,.08f)*caustic;
    c+=float3(.27f,.085f,.10f)*glow((q.y+.48f+.37f*q.x)/.66f);
    float facet=dot(norm,float2(-.37f,-.71f));
    float crown=smoothstep(.049f,.051f,d);
    c*=1.f-.23f*edge+crown*(.38f*facet-.19f);
    c+=float3(.52f,.18f,.11f)*glow((d-.052f)/.0014f)*abs(facet);
    c+=float3(.32f,.13f,.05f)*glow((d-.063f)/.005f)*max(-facet,0.f);
    c+=studio(r,p)*.88f;
    c+=float3(.67f,.24f,.23f)*glow((d-.069f)/.0025f);
    return c;
}
float4 shade(float2 p,float small) {
    float sd=tile(p);
    if(sd>0.f) {
        float shade=.36f*exp(-max(tile(p-float2(0,.014f)),0.f)/.014f);
        return float4(0.f,0.f,0.f,shade*(1.f-smoothstep(.02f,.07f,sd)));
    }
    float d=hexagon(p);
    float r0=.0156f+.010f*small, r1=.0138f+.009f*small;
    float d0=d-.263f,d1=d-.168f;
    float2 norm=outward(p);
    if(abs(d0)<r0) return float4(rail(p,d0,r0,norm,0.f),1.f);
    if(abs(d1)<r1) return float4(rail(p,d1,r1,norm,1.f),1.f);
    if(d<.073f) return float4(gem(p,d,norm),1.f);

    float3 base=mix(float3(.053f,.043f,.069f),float3(.20f,.187f,.216f),sq(saturate(.43f-p.y-.24f*p.x)));
    // A shadow and a softer red bounce from each rail fall onto the slate.
    float cast=hexagon(p-float2(.002f,.014f));
    float gap=min(abs(cast-.263f)-r0, min(abs(cast-.168f)-r1,cast-.073f));
    base*=1.f-.78f*glow(max(gap,0.f)/.019f);
    float bounce=min(abs(d0)-r0,min(abs(d1)-r1,d-.073f));
    base+=float3(.25f,.024f,.062f)*exp(-bounce/.024f)*(.24f+.54f*saturate(.5f+1.8f*p.y));
    base+=float3(.15f,.017f,.037f)*glow((p.y-.33f)/.21f)*glow(p.x/.39f);
    float key=saturate(.5f-.78f*p.x-.80f*p.y);
    base+=float3(.64f,.63f,.68f)*glow((sd+.0026f)/.0022f)*(.075f+.86f*sq(key));
    base+=float3(.102f,.09f,.11f)*exp(sd/.013f)*key;
    return float4(base,1.f);
}
kernel void blood_hex(device uchar4 *img [[buffer(0)]], constant BmCustomUni &u [[buffer(1)]], uint2 gid [[thread_position_in_grid]]) {
    if (gid.x>=u.rw || gid.y>=u.rh) return;
    float4 total=0.f;
    int count=u.w<=128?8:4;
    float small=1.f-smoothstep(16.f,96.f,float(u.w));
    for(int y=0;y<count;++y)for(int x=0;x<count;++x){
        float2 p=(float2(gid)+(float2(x,y)+.5f)/float(count))/float(u.w)-.5f;
        total+=saturate(shade(p,small));
    }
    img[gid.y*u.stride+gid.x]=uchar4(round(total.bgra*(255.f/float(count*count))));
}
