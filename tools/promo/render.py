"""Render the SaveMyLiver short. No network, game client or capture device required."""
import argparse
import math
import os
from pathlib import Path
import subprocess
import tempfile

import moderngl as gl
from PIL import Image, ImageDraw, ImageFont

from score import BPM, BEATS, score

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FPS = 60
FPB = 60 * FPS // BPM
DEMO = (24, 40)
WHITE, INK = (1, 1, 1), (.06, .075, .145)
MINT, PINK = (.31, 1, .91), (1, .46, .7)
VERTEX = '''#version 330
out vec2 p;
void main(){
    vec2 a=vec2((gl_VertexID<<1)&2,gl_VertexID&2)*2.-1.;
    p=a*vec2(16./9.,1.); gl_Position=vec4(a,0.,1.);
}'''


def ease(t, start=0, end=1):
    x = max(0, min(1, (t-start)/(end-start)))
    return x*x*(3-2*x)


def pop(t):
    return 0 if t < 0 else 1-math.exp(-3.6*t)*math.cos(5.2*t)


def card(text, latin=False):
    family = 'segoeuisl.ttf' if latin else 'msyhbd.ttc'
    font = ImageFont.truetype(str(Path(os.environ['WINDIR'])/'Fonts'/family), 196)
    left, top, right, bottom = font.getbbox(text)
    im = Image.new('RGBA', (right-left+12, bottom-top+12))
    ImageDraw.Draw(im).text((6-left, 6-top), text, 'white', font=font)
    return im


def glyph(name):
    im = Image.new('RGBA', (640, 640))
    d = ImageDraw.Draw(im)

    def path(points, color='white', r=21):
        d.line(points, color, 2*r, joint='curve')
        for x, y in points:
            d.ellipse((x-r, y-r, x+r, y+r), color)

    if name == 'pad':
        path([(92,421),(129,253),(153,216),(187,194),(217,189),(261,196),
              (379,196),(423,189),(453,194),(487,216),(511,253),(548,421),
              (543,450),(519,469),(486,466),(413,396),(227,396),(154,466),
              (121,469),(97,450),(92,421)], r=22)
        path([(178,297),(280,297)], r=19)
        path([(229,246),(229,348)], r=19)
        for x,y in [(395,324),(453,267)]:
            d.ellipse((x-23,y-23,x+23,y+23),'white')
    elif name == 'check':
        d.ellipse((114,114,526,526), outline='white', width=44)
        path([(222,328),(290,396),(425,249)], r=24)
    elif name == 'stars':
        for x,y,r in [(280,351,222),(466,154,95),(499,461,64)]:
            d.polygon([(x+r*math.cos(i*.04)**3,y+r*math.sin(i*.04)**3) for i in range(158)], 'white')
    elif name == 'arrow':
        points=[(128,64),(553,343),(370,370),(465,531),(371,582),(281,418),(152,552),(128,64)]
        d.polygon(points, '#172039')
        d.line(points, 'white', 24, joint='curve')
    return im


class Film:
    def __init__(self, width, height):
        self.dims = (width, height)
        ctx = self.ctx = gl.create_standalone_context(require=330)
        program = self.prog = ctx.program(vertex_shader=VERTEX,
                                        fragment_shader=(HERE/'film.glsl').read_text(encoding='utf8'))
        self.triangle = ctx.vertex_array(program, [])
        ctx.enable(gl.BLEND)
        self.tex, self.buffers = {}, {}
        for name in ('film', 'screen', 'wall', 'output'):
            tx = ctx.texture(self.dims, 4, dtype='f2' if name == 'film' else 'f1')
            tx.repeat_x = tx.repeat_y = False
            self.buffers[name] = ctx.framebuffer([tx])
            self.tex[name] = tx
        self.load('icon', Image.open(ROOT/'docs/assets/savemyliver-icon.png'))
        for i, f in enumerate(sorted((ROOT/'assets/pets/HuGanJiang/tex').glob('walk_34_*.png'))):
            self.load(f'walk{i}', Image.open(f))
        for name in ('pad', 'stars', 'check', 'arrow'):
            self.load(name, glyph(name))
        for name, text in [('task','游戏日常，交给 AI'), ('desktop','桌面，留给你'),
                           ('share','分享活动包'), ('title','护肝酱'), ('sub','SaveMyLiver')]:
            self.load(name, card(text, name == 'sub'))

    def load(self, name, img):
        rgba = img.convert('RGBA').transpose(Image.Transpose.FLIP_TOP_BOTTOM)
        tx = self.ctx.texture(rgba.size, 4, rgba.tobytes())
        tx.repeat_x = tx.repeat_y = False
        tx.build_mipmaps()
        self.tex[name] = tx

    def draw(self, mode, item=0, xy=(0,0), size=1, turn=(0,0,0), art='icon',
             tint=WHITE, alpha=1, param=0, add=False):
        if size <= .001 or alpha <= 0:
            return
        self.tex[art].use(0)
        self.ctx.blend_func = gl.SRC_ALPHA, gl.ONE if add else gl.ONE_MINUS_SRC_ALPHA
        for key, value in [('mode',mode), ('item',item), ('center',xy), ('size',size),
                           ('turn',turn), ('alpha',alpha), ('tint',tint), ('param',param)]:
            self.prog[key].value = value
        self.triangle.render(vertices=3)

    def sprite(self, art, x, y, h, alpha=1, tint=WHITE, roll=0):
        w = h*self.tex[art].width/self.tex[art].height
        self.draw(1, xy=(x,y), turn=(w,h,roll), art=art, tint=tint, alpha=alpha)

    def label(self, name, t, y, h=.103, tint=INK):
        a = ease(t, 0, .96)
        self.sprite(name, 0, y-.155*(1-a), h, a, tint)

    def shadow(self, x, y, w, h, strength=.25):
        self.draw(4, xy=(x,y), turn=(w,h,0), tint=INK, alpha=strength)

    def rings(self, side, t, radius, strength=1):
        for j, color in enumerate((MINT,PINK)):
            angle = (.37 if j else -.33)+.18*math.cos(t*.57)
            self.draw(3, side, size=radius*(1+j*.09), turn=(angle,.34+.1*j,0),
                      param=t*(1.37 if j else -1.56)+j, tint=color, alpha=strength, add=True)

    def screen(self, b, clip):
        if clip is not None and b < DEMO[1]:
            n = self.dims[0]*self.dims[1]*4
            data = clip.read(n)
            if len(data) != n:
                raise ValueError('Demo must supply 6.4 seconds of video')
            self.tex['screen'].write(data)
            return
        self.buffers['screen'].use()
        self.draw(0, 3)
        t = b-24
        x = min(.93, (t-8)*.1375)
        hop = max(0, 1-((t+2)%4-2)**2*1.8)**2
        y = -.288+.03*abs(math.sin(t*math.pi*2))+.18*hop
        idx = [0,1,2,1][int(t*6)%4]
        self.shadow(x,-.696,.37,.039,.84)
        self.sprite(f'walk{idx}',x,y,.402,roll=.034*math.sin(t*math.pi*3))
        if b >= 40:
            self.sprite('check',-.56,.025,.53*pop(b-40),tint=MINT)
            self.buffers['wall'].use()
            self.draw(0,2)
            self.sprite('arrow',-.38+.57*math.sin(b*.96),.23*math.cos(b*1.2),.25,roll=-.08)

    def frame(self, index, clip=None):
        b = index/FPB
        self.prog['b'].value = b
        if 24 <= b < 48:
            self.screen(b, clip)
        self.buffers['film'].use()
        beat = math.exp(-6*(b%1))
        if b < 8:
            self.draw(0,4)
            move = ease(b, .42, 4.6)
            dive = ease(b, 7.18, 8)
            self.draw(2, 0, (.83*(1-move),.046), 1.72-.96*move+1.9*dive,
                      (.21-.3*move, -.54+.62*move+.46*dive, -.19+.26*move))
        elif b < 16:
            t = b-8
            self.draw(0)
            a = ease(t,0,1.64)
            out = ease(t,6.98,8)
            s = .565+.068*math.cos(t*.8)+.38*(1-a)+.022*beat+.7*out
            self.rings(0,t,s*2.02)
            self.draw(2,1,(0,.04*math.sin(t)),s,
                      (.12*math.sin(t),1.34*(1-a)+.32*math.cos(t*.68)-1.52*out,.13*math.cos(t)),tint=INK)
            self.rings(1,t,s*2.02)
        elif b < 24:
            t = b-16
            self.draw(0,1)
            self.label('task',t-.04,.527,.131)
            for j, (art,col) in enumerate(zip(('pad','stars','check'),[(.19,.22,.57),(.89,.31,.59),(.018,.58,.545)])):
                u=t-j*1.5+(.21 if j == 0 else 0)
                if u < 0:
                    continue
                a = pop(u)
                end = ease(t,7,8)
                x = (j-1)*.864*(1-end)
                y = -.15+.036*math.cos(t*1.41+j)+.61*(1-a)
                self.shadow(x,-.615,.48,.076,.17*a)
                self.draw(2,2,(x,y),.312*a*(1+.035*beat),
                          (-.14,.24*(1-j)+1.5*(1-a)+end*1.52,.065*math.cos(u)),art,col)
        elif b < 40:
            t = b-24
            self.draw(0)
            dolly = ease(t, 0, 2.65)
            pull = ease(t,13.4,16)
            self.draw(2,4,(.0,.0),.62+.374*dolly-.37*pull,
                      (-.22*(1-dolly),-.94*(1-dolly)+.36*pull,.09*(1-dolly)), 'screen')
        elif b < 48:
            t = b-40
            self.draw(0,1)
            a = ease(t,0,1.84)
            exit_move = ease(t,7.15,8)
            self.label('desktop',t+.05,.589,.129)
            for j, name in [(-1,'wall'),(1,'screen')]:
                x = j*.84*a*(1-exit_move)
                y = -.137*a+.021*math.sin(t*1.2+j)
                self.shadow(x,-.694,.87,.082,.16*a)
                self.draw(2,4,(x,y),.624-.194*a,
                          (-.04*a,.36*(1-a)-.221*j*a+j*exit_move*1.47,.019*j*a),name)
        elif b < 56:
            t = b-48
            self.draw(0)
            opening = ease(t,0,2.25)
            snap = ease(t,3.38,4)*.46+ease(t,5.38,6)*.54
            radius = .44+.36*(1-opening)+.079*snap+.014*beat
            gap = .485+.59*(1-snap)
            self.rings(0,t,1.26,.72)
            self.draw(2,5,size=radius,turn=(-.51-.23*math.cos(t*.74),t*.56+.29,.074*math.sin(t)),param=gap)
            self.rings(1,t,1.26,.72)
        elif b < 64:
            t=b-56
            self.draw(0)
            self.label('share',t,.654,.118,WHITE)
            out = ease(t,7.15,8)
            for j in [-2,2,-1,1,0]:
                a = ease(t,abs(j)*1.04-.7,abs(j)*1.04+.65) if j else 1
                s = (.294-.068*abs(j))*(1+.04*beat)
                x = (1 if j>0 else -1)*[0,.813,1.42][abs(j)]*a
                self.draw(2,5,(x*(1-out),-.135+.052*math.sin(t+abs(j))),
                          s*(1+out*2.7),(-.57,.55*t+.47*j,.032*j),param=.49)
        else:
            t=b-64
            self.draw(0,4)
            a = ease(t,0,1.27)
            s=.35+.12*(1-a)+.014*math.sin(t*1.1)*math.exp(-.23*t)
            self.draw(2,1,(0,.027+.224*a),s,(-.26*(1-a),-1.28*(1-a),.11*(1-a)),tint=INK)
            self.label('title',t-.77,-.356,.145,WHITE)
            self.label('sub',t-1.52,-.605,.071,(.74,.82,.94))
            self.draw(6,xy=(.303,.52),size=.175,alpha=math.exp(-7*(t-4)**2),add=True)
        self.tex['film'].build_mipmaps(max_level=6)
        self.buffers['output'].use()
        flash = max(math.exp(-22*(b-k)**2) for k in (8,16,24,40,48,56,64))*.27
        fade = (.33+.67*ease(b,0,.52))*(1-ease(b,71,72))
        self.draw(5,art='film',alpha=fade,param=flash)
        return self.buffers['output'].read(components=4,alignment=1)


def render(path, demo=None):
    w,h = 1920,1080
    film = Film(w,h)
    with tempfile.TemporaryDirectory(dir=os.getenv('PI_SCRATCH_DIR')) as tmp:
        audio = Path(tmp)/'night-shift.wav'
        score(audio)
        decode = None
        cmd = ['ffmpeg','-nostdin','-loglevel','error','-y']
        if demo:
            decode = subprocess.Popen(cmd+['-i',str(demo),'-an','-vf',
                f'fps={FPS},scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,vflip',
                '-frames:v',str((DEMO[1]-DEMO[0])*FPB),'-pix_fmt','rgba','-f','rawvideo','-'],stdout=subprocess.PIPE)
        try:
            with subprocess.Popen(cmd+['-f','rawvideo','-pix_fmt','rgba','-s',f'{w}x{h}',
                    '-r',str(FPS),'-i','-','-i',str(audio),'-vf','vflip,scale=out_color_matrix=bt709',
                    '-c:v','libx264','-crf','16','-preset','fast','-pix_fmt','yuv420p','-colorspace','bt709',
                    '-color_primaries','bt709','-color_trc','bt709','-c:a','aac','-b:a','256k',
                    '-movflags','+faststart',str(path)],stdin=subprocess.PIPE) as enc:
                for i in range(FPB*BEATS):
                    enc.stdin.write(film.frame(i,decode.stdout if decode else None))
            if enc.returncode:
                raise RuntimeError('FFmpeg could not encode the film')
        finally:
            if decode:
                decode.stdout.close()
                if decode.wait():
                    raise RuntimeError('FFmpeg could not read demo')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('--demo', type=Path, help='First 6.4 seconds replace the illustrated journey')
    args = parser.parse_args()
    if args.output.exists():
        parser.error('Choose a new output path; this file already exists.')
    args.output.parent.mkdir(parents=True,exist_ok=True)
    render(args.output,args.demo)
