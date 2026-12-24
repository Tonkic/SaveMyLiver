"""V4: a clean cut plus an optional, explicitly labelled historical reference cut."""
import argparse
from bisect import bisect_right
from contextlib import contextmanager
import math
from pathlib import Path
import subprocess

from PIL import Image, ImageDraw

from extended_cut import END, JOIN, MIX, SEGMENTS
from render import INK, MINT, PINK, WHITE, card, ease
from rough_cut import Assembly, FPS, export_cut

DAILY, EVENT = 1131, 1661
SHOTS = [
    (0, False, '日常', '轻入 · 提问', '循环箭头带出每天反复清日常的烦恼。'),
    (237, False, '新活动', '旋律渐亮', '从熟悉的日常切到没有现成脚本的新活动。'),
    (471, False, '苏醒', '低频靠近', '眼罩亮起，镜头慢慢拉远。'),
    (734, False, '护肝酱', '第一组低鼓', '图标转正，产品名和一句话定位同时出现。'),
    (1001, False, '一句话', '鼓声变轻', '用一句任务示例接到游戏结果，不模拟聊天界面。'),
    (DAILY, True, '清日常', '密集短拍', '补 6 秒日常操作：任务、领取、奖励到账。对照版用旧片 06–12 秒的游戏窗口。'),
    (1491, False, '看画面', '节奏过渡', '回答第二个问题：AI 看画面，打活动。'),
    (EVENT, True, '打活动', '蓄力', '先看一次具体的活动操作。对照版取旧片 12–16 秒，保留游戏画面。'),
    (1901, True, '看结果', '连续重拍', '补同一关卡从最后一步到结算的画面。对照版取旧片 16–20 秒的两路游戏窗口。'),
    (2141, False, '后台', '稳定鼓组', '手柄和鼠标分开运动，说明游戏在后台、键鼠仍归你。'),
    (2408, False, '用原 AI', '短促起音', '突出可以沿用熟悉的 AI，不承诺所有客户端都兼容。'),
    (JOIN, False, '跑通', '原曲拼接 · 120 ms', '把已经跑通的流程用三个相连的节点表示。'),
    (2864, False, '分享', '低频加厚', '节点收拢，纸飞机飞向下一位玩家。只分享流程，不分享账号。'),
    (3237, False, '回望', '鼓点渐疏', '眼罩闭合，呼应片头的两个问题。'),
    (3528, False, '收标', '最后一击 → 余音', '护肝酱和 SaveMyLiver 随尾奏淡出。'),
]
STARTS = [shot[0] for shot in SHOTS]
COPY = {
    'again':'又要清日常？', 'new':'新活动，没脚本？', 'agent':'让你的 AI 帮你玩游戏',
    'request':'帮我清一下今天的日常', 'eyes':'AI 看画面', 'play':'打活动',
    'parallel':'游戏在后台', 'keys':'键鼠留给你', 'same':'用你熟悉的 AI',
    'flow':'跑通一次', 'pack':'存成活动包', 'give':'把时间，还给你',
    'archive':'旧版画面', 'prizes':'日常领奖', 'limited':'限时活动',
}
BLUE = (.51,.68,1.)


def symbol(name):
    im = Image.new('RGBA',(640,640))
    d = ImageDraw.Draw(im)
    if name == 'loop':
        for origin in [-48,132]:
            d.arc((114,114,526,526), origin, origin+126, fill='white', width=44)
            angle = math.radians(origin+126)
            x,y = 320+184*math.cos(angle),320+184*math.sin(angle)
            d.polygon([(x+r*math.cos(angle+q),y+r*math.sin(angle+q))
                       for r,q in [(84,math.pi/2),(79,0),(79,math.pi)]],fill='white')
    elif name == 'mouse':
        d.rounded_rectangle((142,67,498,573),radius=178,outline='white',width=36)
        d.rounded_rectangle((297,151,343,265),radius=23,fill='white')
    elif name == 'ring':
        d.ellipse((8,8,632,632),outline='white',width=6)
    elif name == 'dot':
        d.ellipse((6,6,634,634),fill='white')
    elif name == 'line':
        d.rectangle((0,287,640,353),fill='white')
    return im


# The reference is a finished horizontal 30 fps edit, not a raw capture. Keep
# the baked-in claims, desktop chrome, captions and audio out of the new cut.
@contextmanager
def source_frames(path):
    with subprocess.Popen(['ffmpeg','-v','error','-nostdin','-ss','6','-i',str(path),
            '-an','-frames:v','420','-vf','scale=1920:1080','-pix_fmt','rgb24',
            '-f','rawvideo','-'],stdout=subprocess.PIPE) as proc:
        try:
            yield proc.stdout
        finally:
            proc.stdout.close()
    if proc.returncode:
        raise RuntimeError('Could not decode the 36-second reference edit')


class Story(Assembly):
    def __init__(self):
        super().__init__()
        self.reference = None
        for name,text in COPY.items():
            self.load(name,card(text))
        for name in ('loop','mouse','ring','dot','line'):
            self.load(name,symbol(name))

    def glow(self,x,y,col,strength=.27,width=1.15):
        self.draw(4,xy=(x,y),turn=(width,.77*width,0),tint=col,alpha=strength,add=True)

    def light(self,x,y,col,r=.04):
        if r <= 0:
            return
        self.glow(x,y,col,.52,6*r)
        self.sprite('dot',x,y,r,tint=col)

    def connect(self,x1,x2,y,col):
        if x2 > x1:
            self.draw(1,xy=((x1+x2)/2,y),turn=((x2-x1)/2,.013,0),art='line',tint=col)

    def read_clip(self,n):
        if n%2:
            return
        raw = self.reference.read(1920*1080*3)
        if len(raw) != 1920*1080*3:
            raise ValueError('Incomplete reference video')
        im = Image.frombytes('RGB',(1920,1080),raw)
        boxes = {'daily_clip':(806,260,1818,684)} if n < 360 else {
            'left':(94,342,930,706), 'right':(990,342,1824,706)}
        for name,box in boxes.items():
            if name == 'right' and n < 600:
                continue
            clip = im.crop(box)
            if name not in self.tex:
                mask = Image.new('L',clip.size)
                ImageDraw.Draw(mask).rounded_rectangle((0,0,clip.width-1,clip.height-1),22,fill=255)
                self.tex[name] = self.ctx.texture(clip.size,4)
                self.tex[name].repeat_x = self.tex[name].repeat_y = False
                self.masks[name] = mask
            clip.putalpha(self.masks[name])
            self.tex[name].write(clip.transpose(Image.Transpose.FLIP_TOP_BOTTOM).tobytes())

    def evidence(self,index):
        daily = index < EVENT
        n = index-DAILY if daily else index-EVENT+360
        self.read_clip(n)
        self.draw(0,4)
        self.glow(-.62,.13,MINT,.2,1.48)
        self.glow(1.,-.27,BLUE,.29,1.19)
        self.sprite('prizes' if daily else 'limited',0,.695,.080)
        if daily:
            self.sprite('daily_clip',0,0,.503+.024*ease(n,0,360))
        else:
            a = ease(n,585,635)
            self.sprite('left',-.827*a,0,.545-.211*a)
            if n>=600:
                self.sprite('right',.827+.98*(1-a),0,.334,ease(n,600,635))
        self.sprite('archive',0,-.746,.046,tint=(.72,.79,.88))

    def frame(self,index):
        i = bisect_right(STARTS,index)-1
        start,empty,*_ = SHOTS[i]
        if empty and self.reference is None:
            return self.black
        if start==3528:
            return super().frame(1851+(index-start)*429/(END-start))
        t = (index-start)/(STARTS[i+1]-start)
        a, out = ease(t,0,.22), ease(t,.82,1)
        self.buffers['film'].use()
        self.prog['b'].value = index/29.
        self.draw(0,4)
        fade = 1.
        if empty:
            self.evidence(index)
        elif start in (0,237):
            first = start==0
            col = PINK if first else MINT
            self.glow(-.95+t*1.6,.24,col,.22,1.5)
            self.glow(.84,-.4,BLUE,.13)
            self.sprite('loop' if first else 'pad',0,.27,.254+.024*a,a,col,
                        1.5*t if first else .13*math.cos(t*5))
            self.sprite('again' if first else 'new',0,-.176-.069*(1-a),.163+.006*t,a)
            fade = (ease(t,0,.37) if first else .4+.6*a)*(1-.88*out)
        elif start == 471:
            self.prog['b'].value = .1+5.94*t
            self.draw(2,0,(.22*(1-a),.052),.81+.56*(1-ease(t,0,.62)),
                      (.12-.19*a,-.46+.54*ease(t,0,.74),-.1+.15*a))
            fade = .23+.77*a
        elif start == 734:
            x = -.78*ease(t,0,.36)
            self.glow(x,0,MINT,.14,1.36)
            self.draw(2,1,(x,.012),.415+.19*(1-a),(.12*(1-a),1.02*(1-a)+.12*math.cos(t*5),.08*(1-a)),tint=INK)
            self.sprite('title',.51,.128,.184,ease(t,.16,.41))
            self.sprite('agent',.51,-.207,.077,ease(t,.28,.53),MINT)
            fade = 1-.89*out
        elif start == 1001:
            self.glow(.45,0,BLUE,.23)
            self.sprite('stars',0,.24,.137,a,MINT,.28*(1-a))
            self.sprite('request',0,-.119,.119,a)
            self.connect(-1.29,-1.29+2.58*ease(t,.1,.8),-.363,MINT)
        elif start == 1491:
            self.glow(0,.05,MINT,.19,1.57)
            self.sprite('eyes',0,.174-.08*(1-a),.118,a)
            self.sprite('play',0,-.192,.221,ease(t,.21,.4),MINT)
            fade = 1-.8*out
        elif start == 2141:
            # The two icons leave the same point and move independently.
            for j,art,col in [(-1,'pad',BLUE),(1,'mouse',MINT)]:
                x = j*.59*ease(t,0,.35)
                y = .275+.052*math.sin(t*7+j*1.4)
                self.glow(x,y,col,.27,.69)
                self.sprite(art,x,y,.328-.069*(j>0),a,col,.11*math.sin(t*7+j))
            self.sprite('parallel',-.59,-.304,.087,ease(t,.15,.37))
            self.sprite('keys',.59,-.304,.087,ease(t,.32,.56),MINT)
            fade = 1-.82*out
        elif start == 2408:
            self.rings(0,t*3,1.21,.66*a)
            self.sprite('same',0,0,.161,a)
            self.rings(1,t*3,1.21,.66*a)
            fade = 1-.86*out
        elif start == JOIN:
            self.glow(0,.2,MINT,.19,1.36)
            close = ease(t,.69,1)
            for j in range(3):
                x=(j-1)*.715*(1-close)
                k=ease(t,.03+.205*j,.20+.205*j)
                if j:
                    self.connect(x-.715*(1-close),x-.715*(1-close)*(1-k),.16,MINT)
                self.sprite('ring',x,.16,.122*k,.68,MINT)
                self.light(x,.16,MINT,.052*k)
            self.sprite('flow',0,-.313,.112,a*(1-close))
            self.draw(6,xy=(0,.16),size=.035+.32*close,alpha=close,add=True)
        elif start == 2864:
            self.glow(.5,.23,BLUE,.33,1.62)
            depart = ease(t,.7,1)
            scale = ease(t,0,.23)
            x=-.065+.068*math.sin(t*7)+2.47*depart
            self.sprite('paper',x,.236+.055*math.cos(t*7)+1.01*depart,.395*scale,
                        roll=.75*(1-scale)-.24*depart)
            self.sprite('pack',0,-.39,.117,ease(t,.09,.24)*(1-ease(t,.4,.53)))
            self.sprite('share',0,-.39,.117,ease(t,.49,.64)*(1-out),MINT)
            self.draw(6,xy=(0,.16),size=.36,alpha=1-scale,add=True)
        elif start == 3237:
            self.prog['b'].value = 4.4-3.47*ease(t,.34,.83)
            self.draw(2,0,(0,.218),.514+.08*(1-a),(.02,-.21+.24*a,.027))
            self.sprite('give',0,-.402,.105,ease(t,.19,.4))
            fade = a*(1-.85*out)
        self.tex['film'].build_mipmaps(max_level=6)
        self.buffers['output'].use()
        self.draw(5,art='film',alpha=max(.00001,fade))
        return self.buffers['output'].read(components=4,alignment=1)


def export(music,reference,out):
    film = Story()
    export_cut(music,out,film,SHOTS,END,SEGMENTS,MIX,4)
    export_review(film,reference,out,4,END)


def export_review(film,reference,out,version,end):
    # Reuse the master audio bit-for-bit. Never map the old promo's soundtrack.
    target = out/f'Night-Shift-V{version}-review.mp4'
    with source_frames(reference) as frames:
        film.reference = frames
        film.masks = {}
        with subprocess.Popen(['ffmpeg','-nostdin','-loglevel','error','-n','-f','rawvideo',
                '-s','1920x1080','-pix_fmt','rgba','-r',str(FPS),'-i','-',
                '-i',str(out/f'Night-Shift-V{version}.mp4'),'-map','0:v','-map','1:a:0',
                '-vf','vflip,scale=out_color_matrix=bt709','-c:v','libx264','-crf','16',
                '-preset','fast','-pix_fmt','yuv420p','-colorspace','bt709','-color_primaries','bt709',
                '-color_trc','bt709','-c:a','copy','-movflags','+faststart',str(target)],stdin=subprocess.PIPE) as enc:
            for i in range(end):
                enc.stdin.write(film.frame(i))
        if enc.returncode:
            raise RuntimeError('Review encode failed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('music',type=Path)
    parser.add_argument('reference',type=Path)
    parser.add_argument('output',type=Path)
    args = parser.parse_args()
    if not args.music.is_file() or not args.reference.is_file() or args.output.exists():
        parser.error('Supply the original song, old promo and a new destination.')
    export(args.music,args.reference,args.output)
