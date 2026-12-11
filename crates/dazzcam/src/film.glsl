#extension GL_OES_EGL_image_external : require
precision highp float;
// Live preview / video version of dazz_core::render. Same stage order:
// lens (linear light) -> exposure, flash -> spectral response, halation,
// smear -> characteristic curve -> processing -> grain and overlays.
varying vec2 vUv;
uniform samplerExternalOES uCamera;
uniform sampler2D uGrain, uVignette, uLeak, uMask, uFrame;
uniform vec4 uG[17];
uniform mat4 uMatrix;
uniform float uAspect, uSourceAspect, uTime;

#define EXPOSURE uG[0].x
#define CONTRAST uG[0].y
#define SATURATION uG[0].z
#define TEMPERATURE uG[0].w
#define TINT uG[1].x
#define FADE uG[1].y
#define MONO uG[1].z
#define SPLIT uG[1].w
#define LIFT uG[2].xyz
#define BLOOM uG[2].w
#define GAMMA uG[3].xyz
#define BLOOM_THRESHOLD uG[3].w
#define GAIN uG[4].xyz
#define SOFT uG[4].w
#define SHADOW_TINT uG[5].xyz
#define CHROMA uG[5].w
#define HIGHLIGHT_TINT uG[6].xyz
#define SCANLINES uG[6].w
#define GRAIN_AMOUNT uG[7].x
#define GRAIN_SCALE uG[7].y
#define VIGNETTE_AMOUNT uG[7].z
#define LEAK_AMOUNT uG[7].w
#define MASK_STRENGTH uG[8].x
#define FISHEYE uG[8].y
#define HAS_GRAIN uG[8].z
#define HAS_VIGNETTE uG[8].w
#define MASK_MODE uG[9].x
#define HAS_FRAME uG[9].y
#define HAS_LEAK uG[9].z
#define FRAME_ALPHA uG[9].w
#define STAR uG[10].x
#define PRISM uG[10].y
#define MASK_ALPHA uG[10].z
#define EXPOSURE_GAIN uG[10].w
#define TOE uG[11].w
#define SHOULDER uG[12].w
#define HALATION uG[13].w
#define GRAIN_CHROMA uG[14].x
#define GRAIN_SIZE uG[14].y
#define NOISE uG[14].z
#define SHARPEN uG[14].w
#define CA uG[15].x
#define CORNER_SOFT uG[15].y
#define CHROMA_BLUR uG[15].z
#define SMEAR uG[15].w
#define FLASH uG[16].x
#define FLICKER uG[16].y
#define TAPE uG[16].z
#define PARALLAX uG[16].w

float lum(vec3 c){return dot(c,vec3(0.2126,0.7152,0.0722));}
float hash(vec2 p){return fract(sin(dot(p,vec2(12.9898,78.233)))*43758.5453);}
float valueNoise(vec2 p){
    vec2 i=floor(p),f=fract(p);f=f*f*(3.0-2.0*f);
    return mix(mix(hash(i),hash(i+vec2(1.0,0.0)),f.x),mix(hash(i+vec2(0.0,1.0)),hash(i+vec2(1.0,1.0)),f.x),f.y);
}
vec3 toLinear(vec3 c){return mix(c/12.92,pow((c+0.055)/1.055,vec3(2.4)),step(vec3(0.04045),c));}
vec3 toDisplay(vec3 c){c=max(c,vec3(0.0));return mix(c*12.92,1.055*pow(c,vec3(1.0/2.4))-0.055,step(vec3(0.0031308),c));}
vec2 cameraUv(vec2 p){
    if(uAspect>uSourceAspect)p.y=(p.y-0.5)*uSourceAspect/uAspect+0.5;
    else p.x=(p.x-0.5)*uAspect/uSourceAspect+0.5;
    // Convert top-left image UV to GL UV once; the matrix already orients the camera.
    return (uMatrix*vec4(p.x,1.0-p.y,0.0,1.0)).xy;
}
// Scene light (linear) at image position p.
vec3 scene(vec2 p){return toLinear(texture2D(uCamera,cameraUv(clamp(p,0.0,1.0))).rgb);}

// Equisolid fisheye + lateral CA (channel: +1 red, 0 green, -1 blue).
vec2 lensUv(vec2 p,float channel){
    vec2 d=(p-0.5)*vec2(uAspect,1.0);
    float halfDiag=0.5*sqrt(uAspect*uAspect+1.0);
    float norm=MASK_MODE>1.5?0.5*min(uAspect,1.0):halfDiag;
    float thetaMax=min(max(FISHEYE,0.0)*2.6,1.45);
    float rd=length(d)/norm;
    if(thetaMax>0.001&&rd>0.000001){
        float theta=min(2.0*asin(min(rd*sin(thetaMax*0.5),0.9999)),1.5);
        d*=tan(theta)/tan(thetaMax)/rd;
    }
    float ca=CA*uAspect/1000.0/halfDiag;
    d*=1.0+channel*ca*dot(d,d)/(halfDiag*halfDiag);
    return 0.5+d/vec2(uAspect,1.0);
}

float curve(float y){
    y=(y-0.5)*CONTRAST+0.5;
    if(SHOULDER>0.0){float s=min(SHOULDER,1.0);float k=1.0-0.3*s;float range=0.3*s;if(y>k)y=k+range*(1.0-exp(-(y-k)/range));}
    if(TOE>0.0){float k=0.25*min(TOE,1.0);if(y<k)y=k*exp((y-k)/k);}
    return y;
}
// Spectral response and white balance (linear light).
vec3 response(vec3 c){
    mat3 m=mat3(uG[11].xyz,uG[12].xyz,uG[13].xyz);
    vec3 wb=pow(max(vec3((1.0+0.18*TEMPERATURE)*(1.0+0.05*TINT),1.0-0.10*TINT,(1.0-0.18*TEMPERATURE)*(1.0+0.05*TINT)),vec3(0.0)),vec3(2.2));
    return max((c*m)*wb,vec3(0.0));
}
// Characteristic curve and print grade (linear in, display out).
vec3 tone(vec3 lin){
    vec3 x=max(toDisplay(lin)*EXPOSURE*GAIN+LIFT,vec3(0.0));
    x=pow(x,1.0/max(GAMMA,vec3(0.01)));
    x=vec3(curve(x.r),curve(x.g),curve(x.b));
    x=FADE*0.14+x*(1.0-FADE*0.14);
    x=mix(vec3(lum(x)),x,SATURATION);
    x=mix(x,vec3(lum(x)),MONO);
    x+=mix(SHADOW_TINT,HIGHLIGHT_TINT,clamp(lum(x),0.0,1.0))*SPLIT*0.28;
    return x;
}
vec2 chromaOf(vec3 d){float y=lum(d);return vec2(d.r-y,d.b-y);}
vec3 withChroma(vec3 d,vec2 delta){float y=lum(d);float r=d.r+delta.x,b=d.b+delta.y;return vec3(r,(y-0.2126*r-0.0722*b)/0.7152,b);}

void main(){
    vec2 p=vec2(vUv.x,1.0-vUv.y);
    float frameNo=floor(uTime*24.0);
    // VHS timebase jitter and head-switching tear (shift the line being read).
    float band=0.0;
    if(TAPE>0.001){
        float line=floor(p.y*480.0);
        band=smoothstep(0.955,1.0,p.y);
        p.x-=(hash(vec2(line,frameNo))-0.5)*TAPE*1.4/1000.0+TAPE*0.022*band*(0.6+0.8*hash(vec2(line,frameNo+7.0)));
    }
    float r=length((p-0.5)*vec2(uAspect,1.0))/(0.5*sqrt(uAspect*uAspect+1.0));
    vec2 q=lensUv(p,0.0);

    // 1. Lens.
    vec3 c=(abs(CA)>0.01)?vec3(scene(lensUv(p,1.0)).r,scene(q).g,scene(lensUv(p,-1.0)).b):scene(q);
    if(PARALLAX>0.001){vec2 d=vec2(PARALLAX*0.012,0.0);c=c*0.6+(scene(q+d)+scene(q-d))*0.2;}
    if(PRISM>0.001){
        vec3 a=scene(q+vec2(0.035,-0.0175*uAspect)),b=scene(q+vec2(-0.035,0.0175*uAspect));
        c=mix(c,vec3(a.r,(a.g+b.g)*0.5,b.b),PRISM*0.28);
    }
    float threshold=toLinear(vec3(clamp(BLOOM_THRESHOLD,0.0,0.99))).x;
    if(STAR>0.001){
        for(int i=1;i<=10;i++){
            float d=float(i)*0.006;vec2 s=vec2(d,d*uAspect);
            vec3 a=scene(q+s),b=scene(q-s),e=scene(q+vec2(s.x,-s.y)),f=scene(q+vec2(-s.x,s.y));
            vec4 gates=clamp((vec4(lum(a),lum(b),lum(e),lum(f))-threshold)/max(1.0-threshold,0.01),0.0,1.0);
            c+=(a*gates.x+b*gates.y+e*gates.z+f*gates.w)*STAR*(11.0-float(i))/150.0;
        }
    }
    if(SOFT>0.001||BLOOM>0.001||CORNER_SOFT>0.001){
        vec2 st=vec2(0.006,0.006*uAspect);
        vec3 b=(scene(q+st)+scene(q-st)+scene(q+vec2(st.x,-st.y))+scene(q+vec2(-st.x,st.y)))*0.25;
        c=mix(c,b,clamp(SOFT,0.0,1.0));
        if(CORNER_SOFT>0.001){
            vec2 w=st*2.5;
            vec3 b2=(scene(q+vec2(w.x,0.0))+scene(q-vec2(w.x,0.0))+scene(q+vec2(0.0,w.y))+scene(q-vec2(0.0,w.y)))*0.25;
            c=mix(c,(b+b2)*0.5,clamp(CORNER_SOFT,0.0,1.0)*smoothstep(0.25,1.0,r));
        }
        c+=b*clamp((lum(b)-threshold)/max(1.0-threshold,0.01),0.0,1.0)*BLOOM*1.2;
    }

    // 2. Exposure: EV + recipe stops, cine flicker, on-camera flash.
    float gain=EXPOSURE_GAIN;
    if(FLICKER>0.0)gain*=exp2(FLICKER*(hash(vec2(frameNo,3.1))*2.0-1.0));
    float light=gain;
    if(FLASH>0.0){float f=clamp(FLASH,0.0,1.0);light*=1.0+f*1.6/(1.0+5.0*r*r);}
    c*=light;

    // 3. Capture medium.
    c=response(c);
    if(HALATION>0.001){
        float h=0.0;
        for(int i=0;i<8;i++){
            float a=float(i)*0.785398;float rad=(i<4)?0.015:0.035;
            float l=lum(scene(q+vec2(cos(a)*rad/uAspect,sin(a)*rad)))*gain;
            float k=clamp((l-0.35)/0.65,0.0,1.0);h+=l*k*k;
        }
        c+=h/8.0*HALATION*vec3(1.6,0.45,0.12);
    }
    if(SMEAR>0.001){
        float s=0.0;
        for(int i=0;i<24;i++){s+=max((lum(scene(vec2(q.x,(float(i)+0.5)/24.0)))*gain-0.85)/0.15,0.0);}
        c+=s/24.0*SMEAR*4.0;
    }

    // 4. Characteristic curve.
    vec3 lin=c;
    c=tone(lin);

    // 5. Processing.
    if(SHARPEN>0.001){
        vec2 st=vec2(1.0/900.0,uAspect/900.0);
        vec3 b=(scene(q+vec2(st.x,0.0))+scene(q-vec2(st.x,0.0))+scene(q+vec2(0.0,st.y))+scene(q-vec2(0.0,st.y)))*0.25;
        c+=(lum(toDisplay(lin))-lum(toDisplay(response(b*light))))*SHARPEN*1.2;
    }
    if(CHROMA_BLUR>0.01||abs(CHROMA)>0.01){
        vec2 centre=chromaOf(toDisplay(lin));
        vec2 delta=vec2(0.0);
        if(CHROMA_BLUR>0.01){
            float k=CHROMA_BLUR/1000.0;
            vec2 sum=vec2(0.0);
            for(int i=-2;i<=2;i++){sum+=chromaOf(toDisplay(response(scene(q+vec2(float(i)*k,0.0))*light)));}
            delta=sum/5.0-centre;
        }
        if(abs(CHROMA)>0.01){
            float shift=CHROMA/1000.0;
            // Move chroma only (Cr right, Cb left) so grey edges stay grey.
            delta.x+=chromaOf(toDisplay(response(scene(q+vec2(shift,0.0))*light))).x-centre.x;
            delta.y+=chromaOf(toDisplay(response(scene(q-vec2(shift,0.0))*light))).y-centre.y;
        }
        c=withChroma(c,delta*SATURATION);
    }
    if(band>0.0)c+=(hash(gl_FragCoord.xy+frameNo)-0.5)*TAPE*0.3*band;

    // 6. Grain, noise, overlays.
    if(GRAIN_AMOUNT>0.001){
        float l=clamp(lum(c),0.0,1.0);
        float k=2.0*GRAIN_AMOUNT*4.0*l*(1.0-l)*0.55;
        vec2 jitter=vec2(fract(uTime*0.31),fract(uTime*0.17));
        vec3 g;
        if(HAS_GRAIN>0.5){
            vec2 uv=p/max(GRAIN_SCALE,0.08)+jitter;
            float mono=lum(texture2D(uGrain,fract(uv)).rgb)-0.5;
            g=vec3(mono);
            if(GRAIN_CHROMA>0.0){
                vec3 layers=vec3(lum(texture2D(uGrain,fract(uv+vec2(0.37,0.11))).rgb),lum(texture2D(uGrain,fract(uv+vec2(0.71,0.53))).rgb),lum(texture2D(uGrain,fract(uv+vec2(0.19,0.83))).rgb))-0.5;
                g=mix(g,layers,clamp(GRAIN_CHROMA,0.0,1.0));
            }
        }else{
            vec2 cell=p*vec2(1000.0,1000.0/uAspect)/max(GRAIN_SIZE,0.6)+frameNo*17.0;
            float mono=(valueNoise(cell)-0.5)*1.7;
            g=vec3(mono);
            if(GRAIN_CHROMA>0.0){
                vec3 layers=(vec3(valueNoise(cell+31.7),valueNoise(cell+57.3),valueNoise(cell+83.9))-0.5)*1.7;
                g=mix(g,layers,clamp(GRAIN_CHROMA,0.0,1.0));
            }
        }
        c+=g*k;
    }
    if(NOISE>0.001){
        float l=clamp(lum(c),0.0,1.0);
        float w=0.25+0.75*(1.0-l)*(1.0-l);
        vec2 f=gl_FragCoord.xy+frameNo*13.0;
        float lumaNoise=hash(f)-0.5;
        c+=(lumaNoise*0.35+(vec3(hash(f+1.3),hash(f+2.7),hash(f+4.1))-0.5)*0.65)*NOISE*0.22*w;
    }
    if(HAS_VIGNETTE>0.5)c*=1.0-clamp(VIGNETTE_AMOUNT,0.0,1.0)*(1.0-lum(texture2D(uVignette,p).rgb));
    else c*=1.0-VIGNETTE_AMOUNT*smoothstep(0.35,1.0,length((p-0.5)*2.0)/1.41421356);
    if(HAS_LEAK>0.5){vec3 leak=texture2D(uLeak,p).rgb*LEAK_AMOUNT;c=1.0-(1.0-c)*(1.0-leak);}
    if(MASK_MODE>0.5){
        vec2 squareScale=max(vec2(uAspect,1.0/uAspect),vec2(1.0));
        vec2 maskUv=MASK_MODE>1.5?0.5+(p-0.5)*squareScale:p;
        vec4 mask=texture2D(uMask,clamp(maskUv,0.0,1.0));
        float keep=MASK_ALPHA>0.5?mask.a:lum(mask.rgb);
        if(MASK_STRENGTH<0.0)keep=1.0-keep;
        c*=mix(1.0,keep,abs(MASK_STRENGTH));
    }
    if(HAS_FRAME>0.5){vec4 frame=texture2D(uFrame,p);if(FRAME_ALPHA>0.5)c=mix(c,frame.rgb,frame.a);else c*=lum(frame.rgb);}
    c*=1.0-SCANLINES*(0.5+0.5*sin(p.y*960.0*3.14159265));
    gl_FragColor=vec4(clamp(c,0.0,1.0),1.0);
}
