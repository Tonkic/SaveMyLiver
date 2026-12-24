#version 330
// All passes use screen half-height as their spatial unit. Time is in beats.
in vec2 p;
out vec4 frag;
uniform sampler2D art;
uniform float b, size, alpha, param;
uniform vec2 center;
uniform vec3 turn, tint;
uniform int mode, item;
const float aspect = 16./9.;
const vec2 frame = vec2(aspect, 1.);
const vec3 mint = vec3(.22,1.,.9), rose = vec3(1.,.48,.78), iris = vec3(.44,.44,1.);
mat2 rot(float a){ float c=cos(a),s=sin(a); return mat2(c,s,-s,c); }
float sat(float v){return clamp(v,0.,1.);}
float sq(float x){return x*x;}
float hash(vec2 v){
    vec3 a = fract(vec3(v.xyx)*vec3(.1031,.103,.0973));
    a += dot(a,a.yzx+33.33); return fract((a.x+a.y)*a.z);
}
float line(vec2 v, vec2 a, vec2 z){
    vec2 d=z-a; return length(v-a-d*sat(dot(v-a,d)/dot(d,d)));
}
float box(vec2 v, vec2 h, float r){
    vec2 q=abs(v)-h+r; return length(max(q,0.))+min(max(q.x,q.y),0.)-r;
}
float edge(float d){return 1.-smoothstep(-.0025,.0025,d);}
float pulse(float t){return exp(-7.*fract(t));}
float spark(vec2 v){
    v=abs(v); float x=length(sqrt(v));
    return exp(-dot(v,v)*15.) + .9*max(0.,1.-x*x*1.3)*exp(-v.x*v.y*130.);
}
vec3 dust(vec2 v, float speed){
    vec3 c=vec3(0.);
    for(int j=0;j<3;j++){
        float i=float(j);
        vec2 u=rot(i*2.1)*(v*(3.+i*4.))+vec2(.09,-.16)*b*speed;
        float id=hash(floor(u));
        vec2 k=fract(u)-.2-.6*vec2(id,hash(floor(u)+2.));
        float tw=.5+.5*cos(42.*id+b*.96);
        float d=length(k);
        c+=mix(iris,mint,id)*(.15+.85*tw)*(
            exp(-d*d*1800.)*.8+exp(-d*d*110.)*.09+step(.934,id)*spark(k*5.));
    }
    return c;
}
vec3 sky(vec2 v){
    float phase=b*.24;
    vec3 c=vec3(.014,.018,.039);
    vec2 a=v-vec2(.65*sin(phase),.6*cos(phase*.8));
    c+=vec3(.04,.08,.18)*exp(-1.65*dot(a,a));
    c+=vec3(.13,.043,.145)*exp(-1.6*sq(length(v+vec2(.78,.5))));
    c+=vec3(.01,.145,.156)*exp(-1.8*sq(length(v-vec2(1.05,.35))));
    c+=dust(v,.45)*(.35+.12*pulse(b));
    return c;
}
// Soft layered folds for the desktop wallpaper and the high-key studio shots.
vec3 satin(vec2 v){
    vec3 c=mix(vec3(.77,.81,.99),vec3(1.,.947,.993),sat(.5-.4*v.y));
    for(int j=0;j<6;j++){
        float i=float(j);
        vec2 u=rot(-.36+.14*sin(.16*b+i*.38))*v;
        float d=u.y+.55-.22*i+.33*sin(1.95*u.x+.18*b+i*.58);
        vec3 col=mix(vec3(.42,.58,.99),vec3(.99,.54,.8),.5+.5*cos(i+.22*b));
        c=mix(c,col,.39*exp(-abs(d)*2.9)*smoothstep(-.02,.01,d));
        c+=vec3(.118,.14,.15)*exp(-abs(d)*5.);
    }
    return c;
}
float ridge(float x){
    float i=floor(x),a=fract(x);
    return mix(hash(vec2(i,2.)),hash(vec2(i+1.,2.)),a);
}
vec3 journey(vec2 v){
    float t=b-24.;
    float x=v.x,y=v.y;
    float water=-.425;
    float ripple=hash(floor(v*vec2(17.,390.))+floor(b*9.));
    if(y<water){y=2.*water-y; x+=.17*(ripple-.5)*(water-v.y);}
    vec2 u=vec2(x,y);
    float g=exp(-2.65*abs(y+.1));
    vec3 c=mix(vec3(.032,.052,.21),vec3(.42,.27,.72),sat(.87-y));
    c+=vec3(.55,.21,.12)*g;
    vec2 moon=u-vec2(.86-.015*t,.31);
    float d=length(moon);
    c+=vec3(.49,.28,.21)*exp(-d*3.4);
    c+=dust(u,.17)*.9;
    c=mix(c,mix(vec3(1.,.72,.7),vec3(1.12,1.1,.96),sat(.5+moon.y*2.)),edge(d-.302));
    for(int j=0;j<3;j++){
        float i=float(j);
        float a=x*1.23+.047*t*(1.+i)+13.*i;
        float h=.48*ridge(a)+.17*ridge(a*3.)+.053*ridge(a*17.);
        float level=y+.32+.129*i-h;
        vec3 mountain=mix(vec3(.36,.265,.57),vec3(.042,.059,.18),i*.5);
        mountain+=vec3(.078,.12,.18)*smoothstep(.0,.34,-level);
        c=mix(c,mountain,edge(level));
    }
    float city=x*18.+b*2.2;
    float h=.24*hash(vec2(floor(city),7.));
    if(y<water+h){
        c=vec3(.034,.054,.145);
        c+=vec3(.91,.65,.99)*step(.83,hash(floor(vec2(city*3.,y*60.))))
            *step(.58,fract(city*3.))*step(.5,fract(y*60.));
    }
    if(v.y<water) c=c*vec3(.52,.68,.92)+vec3(.056,.084,.2)*ripple;
    c+=vec3(.9,.5,.9)*exp(-abs(v.y-water)*240.);
    float floorY=v.y+.68;
    c+=mint*.62*exp(-abs(floorY)*168.)+iris*.17*exp(-abs(floorY)*9.);
    // Three pickups, each with a radial particle burst on its exact chime.
    for(int j=0;j<3;j++){
        float i=float(j),dt=t-4.*(i+1.);
        vec2 a=v-vec2(-.55+.55*i-dt*.226,-.105+.055*cos(dt*3.));
        if(dt<0.){
            float gem=abs(a.x)*1.32+abs(a.y);
            vec3 f=mix(mint,vec3(1.),sat(.36+5.*a.y-3.*a.x));
            if(a.y<0.) f=mix(iris,mint,step(0.,a.x));
            c=mix(c,f,edge(gem-.112));
            c+=mint*(.54*exp(-gem*10.)+.85*exp(-abs(gem-.152)*220.));
        } else if(dt<1.75){
            float life=exp(-2.4*dt);
            c+=mint*life*1.35*exp(-80.*sq(length(a)-.46*(1.-life)));
            for(int k=0;k<13;k++){
                vec2 dir=rot(float(k)*2.4)*vec2(.18+.04*float(k),0.);
                c+=mix(mint,rose,fract(float(k)*.34))*spark((a-dir*(1.-life))*12.)*life*3.;
            }
        }
        vec2 q=v-vec2((i-1.)*.16,.754);
        float mark=abs(q.x)+abs(q.y);
        c+=vec3(.85)*exp(-abs(mark-.055)*205.);
        if(dt>=0.) c+=mint*edge(mark-.055)+mint*exp(-mark*16.);
    }
    return c;
}
// Rounded enamel with a separately controllable face radius and edge bevel.
float shape(vec3 q){
    vec2 h=vec2(1.);float depth=.149,r=.252,w=.072;
    if(item==0){
        h=vec2(1.65,.668);depth=.235;r=.58;w=.155;
        q.z+=.118*q.x*q.x; q.y+=.1*q.x*q.x;
    }else if(item==4){h=vec2(aspect+.046,1.046);depth=.066;r=.099;w=.026;}
    else if(item==5){
        q.y-=clamp(round(q.y/param),-1.,1.)*param;
        q=q.xzy;depth=.226;r=.205;w=.07;
    }
    vec2 a=vec2(box(q.xy,h,r),abs(q.z)-depth)+w;
    return length(max(a,0.))+min(max(a.x,a.y),0.)-w;
}
vec3 studio(vec3 r){
    float x=r.x, y=r.y, z=r.z;
    float s=y+.38*x+.14*sin(.56*b);
    vec3 c=vec3(.045,.056,.13);
    c+=mix(rose,iris,.5+.5*x)*.67*exp(-sq((s+.52)*4.));
    c+=vec3(.95,.99,1.)*(1.5*exp(-sq((s-.55)*7.))+1.36*exp(-sq((s+.68)*57.)));
    c+=mint*1.42*exp(-sq((x+.82)*11.));
    c+=rose*1.33*exp(-sq((x-.85)*12.));
    c+=.65*vec3(.58,.75,1.)*exp(-sq((z+.28)*18.));
    return c;
}
vec3 visor(vec3 q,vec3 reflection){
    vec2 a=vec2(q.x,q.y+.1*q.x*q.x);
    float rim=box(a,vec2(1.65,.668),.58);
    vec3 c=vec3(.018,.034,.065)+reflection*.115;
    if(rim>-.099)return reflection*mix(.32,1.,smoothstep(-.096,-.074,rim));
    c+=mint*.48*exp(-abs(rim+.116)*320.)*smoothstep(.2,2.,b);
    vec2 k=vec2(abs(a.x)-.68,a.y);
    vec2 v=floor(k*22.+.5)/22.;
    float wake=smoothstep(1.38,2.04,b);
    float blink=smoothstep(.0,.22,abs(b-5.55));
    float smile=wake*blink;
    float h=(.162-3.24*sq(v.x))*smile;
    float d=length(vec2(max(0.,abs(v.x)-.245),v.y-h));
    float gate=smoothstep(.0,.86,b+.2-.48*a.x);
    float eye=edge(d-.065)*edge(length(k-v)-.019);
    c+=mint*(eye*1.7+.54*exp(-d*10.)+.098*exp(-dot(k,k)*3.4))*gate;
    c+=vec3(.29,.74,.92)*exp(-sq((a.y-.02)*135.))*exp(-sq((b-1.42)*6.));
    return c;
}
vec3 model(vec2 v){
    vec3 ro=vec3(0.,0.,6.),rd=normalize(vec3(v,-6.));
    ro.xy=rot(turn.z)*ro.xy; rd.xy=rot(turn.z)*rd.xy;
    ro.yz=rot(turn.x)*ro.yz; rd.yz=rot(turn.x)*rd.yz;
    ro.xz=rot(turn.y)*ro.xz; rd.xz=rot(turn.y)*rd.xz;
    float t=3.25;
    for(int i=0;i<64;i++){
        float d=shape(ro+t*rd); if(d<.00052)break;
        t+=d*(item==0?.78:1.); if(t>9.)discard;
    }
    vec3 q=ro+t*rd;
    if(shape(q)>.002)discard;
    vec2 h=vec2(.001,0.);
    vec3 n=normalize(vec3(shape(q+h.xyy)-shape(q-h.xyy),shape(q+h.yxy)-shape(q-h.yxy),shape(q+h.yyx)-shape(q-h.yyx)));
    vec3 r=reflect(rd,n);
    r.xz=rot(-turn.y)*r.xz;r.yz=rot(-turn.x)*r.yz;r.xy=rot(-turn.z)*r.xy;
    vec3 env=studio(r);
    float fres=pow(1.-sat(dot(-rd,n)),3.);
    vec3 c=env*(.88+fres)+.055;
    if(item==0){ c=visor(q,env)+env*fres; }
    else if(item==4){
        if(q.z>.059 && box(q.xy,frame,.065)<0.){
            c=textureLod(art,.5+.5*q.xy/frame,0.).rgb+.023*env;
        }else if(q.z>.062)c*=.13;
    }else if(item==5){
        float row=clamp(round(q.y/param),-1.,1.);
        vec3 mat=row>.5?mint:(row<-.5?iris:rose);
        float y=q.y-row*param;
        float d=box(q.xz,vec2(.85),.15);
        c=env*.67+mat*(.14+.35*(y+.23))+.08;
        c+=mat*.95*exp(-abs(y)*38.);
        if(n.y>.99){
            c=vec3(.043,.06,.15)+mat*.15+env*.23;
            c+=mat*(.68*exp(-abs(d)*110.)+.185*exp(-abs(d)*7.));
            vec2 a=q.xz;
            float diamond=abs(a.x)+abs(a.y);
            c+=mat*edge(diamond-.49)*(.86+.42*step(a.x,a.y));
        }
    }else if(q.z>.082){
        float rim=box(q.xy,vec2(1.),.252);
        vec3 base=tint*(.94+.16*q.y-.09*q.x)+env*.096;
        if(item==1)base+=.14*iris*exp(-dot(q.xy,q.xy));
        vec4 icon=textureLod(art,.5+q.xy*.564,0.);
        if(max(abs(q.x),abs(q.y))<.885)base=mix(base,icon.rgb,icon.a);
        base+=.13*env*exp(-sq((q.x-.43*q.y-1.7*sin(.73*b))*3.));
        c=mix(c,base,smoothstep(.032,.086,-rim));
        c+=vec3(.55)*exp(-abs(rim+.069)*175.);
    }
    return c;
}
void main(){
    vec2 v=(p-center)/size;
    vec3 c=vec3(0.);float opacity=alpha;
    if(mode==0){
        c=sky(v);
        if(item==1)c=.62*satin(v)+vec3(.372,.375,.395);
        if(item==2)c=satin(v);
        if(item==3)c=journey(v);
        if(item==4)c=vec3(.018,.023,.055)+sky(v)*.38;
    }else if(mode==1){
        vec2 uv=.5+.5*(rot(turn.z)*v)/turn.xy;
        if(any(greaterThan(abs(uv-.5),vec2(.5))))discard;
        vec4 tx=texture(art,uv); c=tx.rgb*tint;opacity*=tx.a;
    }else if(mode==2){c=model(v);}
    else if(mode==3){
        // Paint an orbit in two passes to put its near arc in front of the hero.
        vec2 u=rot(turn.x)*v;
        if((u.y>0.) != (item==0))discard;
        u.y/=turn.y;
        float a=atan(u.y,u.x), d=abs(length(u)-1.);
        float tail=pow(.5+.5*cos(a-param),5.);
        vec2 q=(u-vec2(cos(param),sin(param)))*vec2(1.,turn.y);
        c=tint*((.18+tail)*exp(-d*320.)+tail*.38*exp(-d*44.)+2.*spark(q*16.));
    }else if(mode==4){
        c=tint;opacity*=exp(-dot(v/turn.xy,v/turn.xy)*2.3);
    }else if(mode==5){
        vec2 uv=.5+.5*p/frame;
        vec3 original=textureLod(art,uv,0.).rgb;
        c=original;
        for(int i=2;i<=6;i++){
            vec3 a=textureLod(art,uv,float(i)).rgb;
            c+=max(vec3(0.),a-.66)*.102*(1.-smoothstep(.48,.92,dot(original,vec3(.333))));
        }
        c+=vec3(hash(gl_FragCoord.xy+floor(b*24.))-.5)*.014;
        c=mix(c,vec3(1.),param)*alpha;
        opacity=1.;
    }else if(mode==6){c=tint*spark(v);}
    frag=vec4(c,opacity);
}
