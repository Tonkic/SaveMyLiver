"""V5 — 36-second, beat-led edit of the supplied music and reference promo."""
import argparse
import math
from bisect import bisect_right
from pathlib import Path

from PIL import Image, ImageDraw

from render import WHITE, MINT, INK, card, ease
from rough_cut import export_cut
from story_cut import Story, BLUE, export_review

END = 2160
SEGMENTS = [(0, 27.4), (1080, 220.15)]
MIX = (
    'asplit=2[a][b];'
    '[a]atrim=start=27.4:end=45.46,asetpts=PTS-STARTPTS[head];'
    '[b]atrim=start=220.09:end=238.15,asetpts=PTS-STARTPTS[tail];'
    '[head][tail]acrossfade=d=0.12:c1=qsin:c2=qsin,'
    'afade=t=in:d=0.65:curve=qsin,afade=t=out:st=34.25:d=1.75,volume=19dB'
)
SHOTS = [
    (0, False, '日常', '前奏 · 两拍落字', '每天都要手动清日常？'),
    (129, False, '新活动', '换色 · 重读后半句', '新活动来了，还得等脚本？'),
    (246, False, '亮眼', '三次短击', '眼罩只亮一次，44 帧内直接切品牌。'),
    (290, False, '亮相', '低鼓落点', '图标落位，说明护肝酱能帮你清日常、打活动。'),
    (405, True, '日常领奖', '连续击点', '日常领取、任务页和奖励。实录版覆盖整个区间；对照版剪去旧片中的菜单停留。'),
    (652, False, '新活动', '转拍', '从清日常转到没有现成脚本的活动。'),
    (739, True, '操作', '动作跟拍', '保留能看清目标与反馈的活动操作，不展示账号或路径。'),
    (934, True, '结算', '挑战成功 · 双窗', '成功画面先单独出现，下一拍带出第二个结果。对照版取自旧片，不代表新版实测。'),
    (1080, False, '后台', '音乐拼接 · 120 ms', '手柄与鼠标向两侧分开，分别说明后台运行和键鼠独立。'),
    (1214, False, '你的 AI', '光轨扫入', '强调可以继续使用熟悉的 AI。'),
    (1343, False, '打包', '节点依次点亮', '跑通的流程可以存成活动包。'),
    (1489, False, '分享', '汇聚 · 飞出', '纸飞机承接流程节点，飞向画面右上角。'),
    (1631, False, '回顾', '三连切', '清日常、打活动、分享流程，三个图标快速回扣。'),
    (1836, False, '时间', '尾奏前停顿', '把时间留给自己。'),
    (1968, False, '收标', '尾音', '产品名保持清晰，最后淡出。'),
]
STARTS = [s[0] for s in SHOTS]
# Timeline frames -> zero-based source frames relative to 00:06 in the 30 fps reel.
# Use piecewise cuts, not interpolation between different game screens.
RETIME = [(405,470,8,51), (470,536,55,116), (536,586,117,143), (586,652,144,179),
          (739,825,189,243), (825,934,244,341), (934,971,342,359), (971,1080,360,419)]
CORAL = (1.,.42,.29)
TEXT = {
    'ask1':'每天都要', 'ask2':'手动清日常？', 'ask3':'新活动来了，', 'ask4':'还得等脚本？',
    'intro':'让 AI 帮你清日常、打活动', 'prompt':'“帮我清一下今天的日常”',
    'challenge':'新活动也交给 AI', 'desktop1':'游戏在后台跑', 'desktop2':'键鼠照常用',
    'keep':'继续用你熟悉的 AI', 'steps':'把跑通的流程', 'store':'存成活动包',
    'send':'分享给朋友', 'recap1':'清日常', 'recap2':'打活动', 'recap3':'分享流程',
    'timeback':'把时间留给自己。',
}


def snap(frames, duration=12):
    """Fast attack, small overshoot, then a steady reading interval."""
    x = max(0., min(1., frames/duration)) - 1.
    return 1 + 2.42*x**3 + 1.42*x*x


def rays():
    im = Image.new('RGBA',(1400,1400))
    draw = ImageDraw.Draw(im)
    for i in range(88):
        a = i*2.39996
        r = 240+(i*73)%389
        x,y = math.cos(a),math.sin(a)
        draw.line((700+x*r,700+y*r,700+x*(r+35+i%8*12),700+y*(r+35+i%8*12)),
                  fill=(255,255,255,88+i%5*30),width=1+i%3)
    return im


class Impact(Story):
    def __init__(self):
        super().__init__()
        self.source_index = -1
        self.load('rays',rays())
        for name,text in TEXT.items():
            self.load(name,card(text))

    def hit(self, f, col, duration=16, strength=1.):
        if 0 <= f < duration:
            u = f/duration
            self.sprite('rays',0,0,1.45+1.42*u,.47*(1-u)**2*strength,col,.032*u)
            self.sprite('ring',0,0,.23+1.85*ease(u,0,1),.29*(1-u)**2*strength,col)

    def punch(self,name,f,y,h,col=WHITE,x=0.,side=0.):
        if f < 0:
            return
        a = snap(f,12)
        self.sprite(name,x+side*(1-a),y-.06*(1-a),h*(1.27-.27*a),ease(f,0,4),col)

    def clip(self,index):
        start,stop,lo,hi = next(row for row in RETIME if row[0]<=index<row[1])
        wanted = lo+round((hi-lo)*(index-start)/(stop-start-1))
        while self.source_index < wanted:
            self.source_index += 1
            self.read_clip(2*self.source_index)
        daily = index < 652
        col = MINT if daily else BLUE
        self.glow(-.55,.05,col,.28,1.62)
        self.glow(1.,-.3,BLUE,.21,1.1)
        self.hit(index-start,col,13,.65)
        self.sprite('prompt' if daily else 'limited',0,.764,.078)
        self.sprite('archive',0,-.806,.045,tint=(.81,.86,.93))
        # Let the reward fill the screen before opening the second result pane.
        bump = .046*math.exp(-(index-start)/5.)
        if daily:
            self.sprite('daily_clip',0,-.015,.588+.025*(index-405)/247+bump)
        else:
            split = ease(index,963,982)
            self.sprite('left',-.839*split,-.015,.61-.269*split+bump*(1-split))
            if index>=971:
                self.sprite('right',.839+.94*(1-split),-.015,.341,ease(index,970,979))

    def frame(self,index):
        i = bisect_right(STARTS,index)-1
        start,empty,*_ = SHOTS[i]
        if empty and self.reference is None:
            return self.black
        f = index-start
        span = (STARTS[i+1] if i+1<len(STARTS) else END)-start
        t = f/span
        self.buffers['film'].use()
        self.prog['b'].value = index/19.
        self.draw(0,4)
        fade = 1.
        if empty:
            self.clip(index)
        elif start in (0,129):
            first = start==0
            col = CORAL if first else MINT
            delay = 29 if first else 30
            self.glow(-.85+1.5*t,.05,col,.24,1.55)
            self.glow(.7,-.36,BLUE,.12)
            self.hit(f-delay,col,21)
            self.punch('ask1' if first else 'ask3',f,.193,.135,WHITE,side=-.77)
            self.punch('ask2' if first else 'ask4',f-delay,-.176,.201,col,side=.58)
            u = ease(f,delay+4,delay+16)
            self.connect(-.63,-.63+1.26*u,-.492,col)
            if first:
                fade = .2+.8*ease(f,0,13)
        elif start==246:
            self.prog['b'].value = .67+2.27*ease(f,8,23)
            self.draw(2,0,(.55*(1-snap(f,19)),.045),.8+.92*(1-snap(f,19))+.59*ease(f,37,44),
                      (-.09,-.49+.56*snap(f,21),-.17+.2*snap(f,24)))
            self.hit(f-15,MINT,14,.6)
        elif start==290:
            a = snap(f,21)
            self.glow(-.81,0,MINT,.25,1.35)
            self.draw(2,1,(-.87*a,0),.408+.34*(1-a),(.09*(1-a),1.15*(1-a)+.13*math.cos(t*5),.13*(1-a)),tint=INK)
            self.punch('title',f-10,.139,.192,WHITE,.583,.54)
            self.punch('intro',f-21,-.223,.074,MINT,.583,.24)
            self.hit(f,MINT,21)
        elif start==652:
            self.glow(.1,.09,MINT,.2,1.46)
            self.sprite('pad',0,.238,.273*snap(f,13),1,MINT,-.18+.24*t)
            self.punch('challenge',f-5,-.232,.145,side=-.6)
            self.hit(f,MINT)
        elif start==1080:
            for j,art,col in [(-1,'pad',BLUE),(1,'mouse',MINT)]:
                x = j*.714*snap(f-3,19)
                self.glow(x,.2,col,.21,.79)
                self.sprite(art,x,.24+.04*math.sin(t*7+j),.348-.081*(j>0),1,col,.22*j*(1-t))
            self.punch('desktop1',f-6,-.312,.091,WHITE,-.714,-.42)
            self.punch('desktop2',f-33,-.312,.091,MINT,.714,.42)
            self.hit(f-5,BLUE)
        elif start==1214:
            self.rings(0,t*5,1.47,.9)
            self.punch('keep',f,0,.142,side=.54)
            self.rings(1,t*5,1.47,.9)
            self.hit(f,MINT)
        elif start==1343:
            self.glow(0,.26,MINT,.27,1.48)
            collapse = ease(f,125,146)
            for j,at in enumerate((0,29,72)):
                a=snap(f-at,12)
                if a<=0:
                    continue
                x=(j-1)*.725*(1-collapse)
                if j:
                    left = x-.725*(1-collapse)
                    self.connect(left,left+(x-left)*ease(f,at,at+9),.271,MINT)
                self.sprite('ring',x,.271,.13*a,.83,MINT)
                self.light(x,.271,MINT,.051*a)
                self.draw(6,xy=(x,.271),size=.25,alpha=math.exp(-(f-at)/6),add=True)
            self.punch('steps',f,-.092,.083)
            self.punch('store',f-49,-.386,.136,MINT)
        elif start==1489:
            self.glow(.12,.18,BLUE,.33,1.6)
            a = snap(f,19)
            depart = ease(f,99,131)
            self.sprite('paper',2.48*depart-.1,.234+.074*math.sin(t*8)+.99*depart,.39*a,roll=.9*(1-a)-.29*depart)
            self.punch('send',f-12,-.408,.132,MINT)
            self.hit(f,MINT,22)
        elif start==1631:
            # Short, contrasting hits before the final full sentence.
            j=bisect_right([1631,1697,1762],index)-1
            k=index-[1631,1697,1762][j]
            col=[MINT,BLUE,CORAL][j]
            self.glow(-.51,0,col,.29,1.22)
            self.draw(2,2,(-.77,0),.334+.23*(1-snap(k,13)),(-.11,1.16*(1-snap(k,15)),.08*math.cos(k*.06)),
                      ['check','pad','paper'][j],(.087,.105,.212))
            self.punch('recap'+str(j+1),k,.0,.17,col,.421,.72)
            self.hit(k,col,14)
        elif start==1836:
            self.glow(.82-t*1.64,.03,MINT,.21,1.59)
            self.punch('timeback',f,0,.155,side=-.36)
            self.hit(f,MINT,19,.64)
        else:
            a = snap(f,17)
            self.draw(2,1,(0,.236),.347+.31*(1-a),(-.14*(1-a),1.1*(1-a),.08*(1-a)),tint=INK)
            self.punch('title',f-7,-.338,.154)
            self.punch('sub',f-13,-.582,.078,(.8,.9,1.))
            self.draw(6,xy=(.31,.518),size=.164,alpha=math.exp(-((f-41)/8)**2),add=True)
            fade = 1-ease(f,153,191)
        self.tex['film'].build_mipmaps(max_level=6)
        self.buffers['output'].use()
        self.draw(5,art='film',alpha=max(.00001,fade))
        return self.buffers['output'].read(components=4,alignment=1)


if __name__ == '__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('music',type=Path)
    parser.add_argument('reference',type=Path)
    parser.add_argument('output',type=Path)
    args=parser.parse_args()
    if not args.music.is_file() or not args.reference.is_file() or args.output.exists():
        parser.error('Supply the original song, old promo and a new destination.')
    film=Impact()
    export_cut(args.music,args.output,film,SHOTS,END,SEGMENTS,MIX,5)
    export_review(film,args.reference,args.output,5,END)
