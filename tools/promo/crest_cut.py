"""V7: place the visible crest, not the edit boundary, on the approved V6 beats."""
import argparse
from bisect import bisect_right
import math
from pathlib import Path

from impact_cut import CORAL
from pulse_cut import AMBER, BLUE, END, INSERTS, Pulse, SHOTS as V6, export
from render import INK, MINT, WHITE, ease

# First column is the pickup. Accents inside each shot use absolute frames so a
# change in shot length cannot stretch the attack away from its musical cue.
CUES = [
    (0, '提问 · 4 / 33'), (108, '换色 · 121 / 150'), (222, '笑眼亮起 · 238'),
    (266, '转正 · 296'), (397, '发送 · 413 / 472'), (500, '领取 · 530'),
    (580, '任务 · 588'), (688, '奖励 · 733 / 755 / 776'), (819, '手柄 · 849'),
    (907, '取景 · 921 / 965'), (1022, '操作 · 1052'), (1131, '反馈 · 1168'),
    (1306, '成功 · 1342'), (1384, '双窗 · 1407 / 1429'), (1497, '手柄 · 1516'),
    (1613, '滚轮 · 1632 / 1661 / 1690'), (1734, '分离 · 1748'),
    (1878, '光轨汇聚 · 1893'), (1995, '对焦 · 2009 / 2067'),
    (2111, '按下 · 2183'), (2255, '复核 · 2269'), (2371, '暂停 · 2385'),
    (2487, '锁定 · 2501'), (2640, '节点 · 2645 / 2674 / 2703'),
    (2775, '封装 · 2789'), (2890, '锁扣 · 2904'), (3000, '起飞 · 3011 / 3119'),
    (3130, '送达 · 3141 / 3184 / 3235'), (3287, '回扣一 · 3300'),
    (3336, '回扣二 · 3350'), (3382, '回扣三 · 3396'), (3430, '回转 · 3441 / 3526'),
    (3601, '余音 · 3615'), (3738, '品牌淡出'),
]
SHOTS = [(start,empty,name,cue,note) for (start,cue),(_,empty,name,_,note) in zip(CUES,V6,strict=True)]
STARTS = [s[0] for s in SHOTS]+[END]


def crest(delta,lead=8,tail=15):
    # Accelerate through the last frame before contact, then release more slowly.
    return max(0.,1-abs(delta)/(lead if delta<0 else tail))**2


def pulse(frame,*beats):
    return max(crest(frame-b) for b in beats)


class Crest(Pulse):
    def wave(self,x,y,dt,color,r=.48,gain=1.):
        if not -8<dt<17:
            return
        # Radius is already legible at dt=0. Both the glow and the visible rim
        # reach full power there, then the wave travels out into a faint echo.
        p=crest(dt,8,17)*gain
        radius=r*(1+dt*(.086 if dt<0 else .036))
        self.glow(x,y,color,.33*p,r*2.25)
        self.sprite('ring',x,y,radius,.89*p,color)
        self.sprite('ring',x,y,radius*.897,.48*p,color)
        self.sprite('rays',x,y,radius*1.75,.41*p,color,.008*dt)

    def land(self,art,dt,x,y,size,col=WHITE,shift=0.,lead=12):
        if dt<=-lead:
            return
        a=ease(dt,-lead,0)
        self.sprite(art,x+shift*(1-a),y-.068*(1-a),size*(.74+.26*a+.095*crest(dt)),a,col)

    def emblem(self,art,dt,x,y,size,col,light=False):
        a=ease(dt,-13,0)
        p=crest(dt)
        if light:
            self.shadow(x,y-size-.096,.57+.14*p,.074,.21)
        self.wave(x,y,dt,col,size*1.59,.75 if light else 1.)
        self.draw(2,2,(x,y-.14*(1-a)),size*(.59+.41*a+.165*p),
                  (-.08,1.28*(1-a)+.16*math.sin(.047*max(dt,0)),.09*(1-a)),art,INK,alpha=a)
        self.draw(6,xy=(x+size*.97,y+size*.97),size=.22,alpha=p,add=True)

    def insert(self,n):
        start,stop,lo,hi=next(row for row in INSERTS if row[0]<=n<row[1])
        wanted=lo+round((hi-lo)*(n-start)/(stop-start-1))
        while self.source_index<wanted:
            self.source_index+=1
            self.read_clip(2*self.source_index)
        daily=n<819
        c=MINT if daily else BLUE
        self.glow(-.55,.05,c,.28,1.62)
        self.glow(1.,-.3,BLUE,.21,1.1)
        # Place accents behind the footage, never over its contents or the label.
        ticks=(530,588,646,704,733,755,776) if daily else (1052,1168,1255,1342,1407,1429)
        for j,b in enumerate(ticks):
            self.wave(-.79 if j%2==0 else .79,0,n-b,c,.83,.8)
        self.sprite('prizes' if daily else 'limited',0,.764,.078)
        self.sprite('archive',0,-.806,.049,tint=(.85,.89,.95))
        accent=pulse(n,*ticks)
        if daily:
            self.sprite('daily_clip',0,-.015,.583+.028*(n-500)/319+.029*accent)
        else:
            split=ease(n,1376,1407)
            self.sprite('left',-.839*split,-.015,.61-.269*split+.023*accent*(1-split)+.015*crest(n-1407))
            if n>=1384:
                self.sprite('right',.839+.94*(1-split),-.015,.341+.015*crest(n-1429),ease(n,1383,1402))

    def observe(self,n,start):
        # Camera brackets follow a star. The pointer tip, not its centre, lands
        # on the target; cursor compression and the contact halo share one apex.
        x=-.71*(1-ease(n,1995,2009))+.65*(ease(n,2046,2067)-ease(n,2244,2269))
        y=.178+.20*math.sin(math.pi*ease(n,2046,2067))
        self.glow(x,y,MINT,.22,1.1)
        if n<2130:
            a=ease(n,1995,2009)*(1-ease(n,2111,2129))
            p=pulse(n,2009,2037,2067,2096)
            self.sprite('focus',x,y,.58-.134*p+.24*(1-a),a,MINT,.19*(1-a))
            self.sprite('stars',x,y,.165+.082*p,a,WHITE,.008*(n-1995))
            for b in (2009,2067):
                self.wave(x,y,n-b,MINT,.44)
        if n>=2111:
            a=ease(n,2111,2125)
            p=crest(n-2183)
            self.sprite('ring',x,y,.27+.098*ease(n,2244,2269)+.044*p,a,MINT)
            self.sprite('dot',x,y,(.058+.04*p)*a,1-ease(n,2220,2244),MINT)
            move=ease(n,2125,2183)
            size=.2-.071*p+.024*crest(n-2153)
            self.sprite('arrow',x+.60*size-1.66*(1-move),y-.8*size-.31*(1-move),size,a*(1-ease(n,2195,2223)))
            self.wave(x,y,n-2125,MINT,.39,.74)
            self.wave(x,y,n-2183,WHITE,.42)
            self.wave(x,y,n-2211,MINT,.54,.62)
            self.wave(x,y,n-2241,MINT,.33,.53)
        if n>=2255:
            p=pulse(n,2269,2299,2327,2356)
            self.sprite('check',x,y,.435*ease(n,2255,2269)+.082*crest(n-2269),1,MINT)
            self.wave(x,y,n-2269,MINT,.52)
            theta=math.tau*ease(n,2269,2356)
            self.light(x+.361*math.cos(theta),y+.361*math.sin(theta),MINT,.025+.025*p)
            self.wave(x,y,n-2356,MINT,.41,.6)
        art,b={1995:('look',2009),2111:('act',2125),2255:('verify',2269)}[start]
        self.land(art,n-b,0,-.526,.106,shift=.32)

    def sharing(self,n,start):
        if start==2640:
            merge=ease(n,2731,2760)
            for j,b in enumerate((2645,2674,2703)):
                dt=n-b
                a=ease(dt,-5 if j==0 else -13,0)
                x=(j-1)*.83*(1-merge)
                if j:
                    gap=.83*(1-merge)
                    self.connect(x-gap,x-gap*(1-a),.21,MINT)
                self.wave(x,.21,dt,MINT,.31)
                self.sprite('ring',x,.21,(.20+.055*crest(dt))*a,1,MINT)
                self.sprite(('focus','arrow','check')[j],x,.21,.15*a*(1+.22*crest(dt)),1-merge)
            self.wave(0,.21,n-2731,MINT,1.03,.71)
            self.wave(0,.21,n-2760,WHITE,.45)
            self.land('steps',n-2674,0,-.425,.114,shift=-.41)
            self.draw(6,xy=(0,.21),size=.56,alpha=crest(n-2760),add=True)
        elif start==2775:
            self.emblem('packet',n-2789,0,.188,.374,BLUE,True)
            self.land('store',n-2817,0,-.54,.13,INK,shift=.52)
            for b,x in ((2846,-.13),(2875,.13)):
                self.wave(x,.188,n-b,BLUE,.26,.72)
        elif start==2890:
            p=pulse(n,2904,2954,2990)
            self.glow(0,.22,BLUE,.23+.17*p,1.44)
            self.sprite('lock',0,.21,.36*ease(n,2890,2904)+.074*p,1,MINT,.18*(1-ease(n,2890,2904)))
            self.wave(0,.21,n-2904,MINT,.48)
            self.wave(0,.21,n-2975,MINT,.35,.73)
            self.land('privacy',n-2933,0,-.409,.108,shift=-.45)
        elif start==3000:
            a=ease(n,3000,3011)
            fly=ease(n,3111,3130)
            p=pulse(n,3011,3069,3119)
            x=-.08-1.22*(1-a)+2.52*fly
            y=.205-.67*(1-a)+.89*fly**2+.064*math.sin((n-3011)*.072)
            self.glow(x,y,BLUE,.26+.19*p,1.55)
            self.wave(x,y,n-3011,BLUE,.66)
            self.wave(x,y,n-3048,MINT,.53,.53)
            self.wave(x,y,n-3091,BLUE,.59,.62)
            # Keep the entire folded wing in frame at the launch accent.
            self.draw(4,xy=(x-.66,y-.024),turn=(.88,.057,0),tint=MINT,alpha=.77*crest(n-3119),add=True)
            self.sprite('paper',x,y,(.37+.076*p)*a,roll=.75*(1-a)-.18*fly+.085*math.sin((n-3011)*.1))
            self.land('send',n-3034,0,-.408,.132,MINT,shift=.38)
            self.draw(6,xy=(x-.49,y+.08),size=.38,alpha=crest(n-3119),add=True)
        else:
            for j,b in enumerate((3141,3184,3235)):
                x=(j-1)*.94
                self.glow(x,0,BLUE,.18,.79)
                self.sprite('ring',x,0,.28,.55,MINT)
                self.sprite('check',x,0,.28*ease(n,b-11,b)+.084*crest(n-b),1,MINT)
                self.wave(x,0,n-b,MINT,.424)
            x=-2.03+1.09*ease(n,3130,3141)+.94*ease(n,3141,3184)+.94*ease(n,3184,3235)+1.38*ease(n,3235,3264)
            self.sprite('paper',x,.424+.105*math.sin((n-3141)*.139),.153+.048*pulse(n,3163,3256),roll=.32)
            self.wave(0,0,n-3271,MINT,1.14,.8)

    def frame(self,n):
        if n>=3738:
            return super().frame(n)
        i=bisect_right(STARTS,n)-1
        start,empty,*_=SHOTS[i]
        t=(n-start)/(STARTS[i+1]-start)
        self.buffers['film'].use()
        self.prog['b'].value=n/23.
        self.draw(0,1 if start in (1613,2775) else 4)
        if empty:
            self.insert(n)
        elif start in (0,108):
            first=start==0
            b,c=(33,CORAL) if first else (150,MINT)
            self.glow(-.84+1.55*t,.04,c,.22,1.55)
            self.wave(0,-.16,n-b,c,.85,.83)
            self.land('ask1' if first else 'ask3',n-b+29,0,.193,.135,shift=-.71,lead=4 if first else 12)
            self.land('ask2' if first else 'ask4',n-b,0,-.176,.194,c,shift=.56)
            self.connect(-.63,-.63+1.26*ease(n,b+8,b+29),-.492,c)
            self.wave(.63,-.492,n-b-29,c,.18,.63)
        elif start==222:
            a=ease(n,222,238)
            self.prog['b'].value=.52+2.19*ease(n,228,238)
            self.draw(2,0,(.55*(1-a),.045),.77+.58*(1-a)+.085*crest(n-238),(-.09,-.52+.57*a,-.17+.2*a))
            self.wave(0,.04,n-238,MINT,.91,.6)
        elif start==266:
            a=ease(n,266,296)
            self.glow(-.81,0,MINT,.22,1.35)
            self.wave(-.87,0,n-296,MINT,.65)
            self.draw(2,1,(-.87*a,0),.401+.067*crest(n-296),(.09*(1-a),1.2*(1-a)+.09*math.sin((n-296)*.057),.13*(1-a)),tint=INK)
            self.land('title',n-296,.583,.139,.19,shift=.48)
            self.land('intro',n-326,.583,-.223,.072,MINT,shift=.24)
            self.draw(6,xy=(-.54,.34),size=.21,alpha=crest(n-355),add=True)
        elif start==397:
            self.glow(-.7+1.4*t,0,MINT,.2,1.36)
            release=ease(n,462,488)
            self.sprite('stars',2.1*release,.29+.93*release,.19*ease(n,397,413)+.05*pulse(n,413,472),1,MINT,.36*(1-t))
            self.land('prompt',n-413,0,-.157,.111,shift=-.52)
            self.connect(-1.18,-1.18+2.36*ease(n,419,442),-.405,MINT)
            self.wave(1.18,-.405,n-442,MINT,.24)
            self.wave(0,.29,n-472,MINT,.38)
        elif start==819:
            self.glow(.1,.09,MINT,.2,1.46)
            self.wave(0,.238,n-849,MINT,.44)
            self.sprite('pad',0,.238,.30*ease(n,819,849)+.07*crest(n-849),1,MINT,-.18+.24*t)
            self.land('challenge',n-849,0,-.232,.14,shift=-.6)
        elif start==907:
            x=-.72+1.44*ease(n,927,965)
            p=pulse(n,921,965)
            self.glow(x,0,BLUE,.25+.22*p,1.3)
            self.sprite('stars',x,0,.18+.108*p,1,MINT,.78*t)
            self.sprite('focus',x,0,.68-.183*p,1,WHITE,.25*(1-ease(n,907,921)))
            for b in (921,965):
                self.wave(x,0,n-b,MINT,.53)
        elif start in (1497,1613):
            dark=start==1497
            side,b,c=(-1,1516,BLUE) if dark else (1,1632,(.19,.31,.76))
            self.emblem('pad' if dark else 'mouse',n-b,side*.887,.02,.422,c,not dark)
            self.land('desktop1' if dark else 'desktop2',n-b,-side*.557,0,.108,WHITE if dark else INK,-side*.51)
            for offset in (29,58):
                self.wave(side*.887,.16,n-b-offset,c,.26,.64)
        elif start==1734:
            for side,art,col in ((-1,'pad',BLUE),(1,'arrow',MINT)):
                x=side*.83*ease(n,1734,1748)
                y=.205*math.sin(t*6+side*.94)
                self.glow(x,y,col,.25,.86)
                self.sprite('ring',x,0,.562,.26,col)
                self.sprite(art,x+.135*math.cos(6*t+side),y,(.33 if side<0 else .194)*(1+.24*crest(n-1748)),1,col,.18*math.sin(7*t+side))
                for b in (1748,1777 if side<0 else 1806,1835):
                    self.wave(x,0,n-b,col,.56,.82)
                self.light(x+.562*math.cos(t*6.28*side),.562*math.sin(t*6.28*side),col,.028)
        elif start==1878:
            p=pulse(n,1893,1921,1951,1980)
            radius=1.48+.54*(1-ease(n,1878,1893))-.137*p
            self.rings(0,t*5,radius,.62+.38*p)
            self.wave(0,0,n-1893,MINT,1.21)
            self.wave(0,0,n-1951,BLUE,1.12,.62)
            self.land('keep',n-1893,0,0,.139,shift=.49)
            self.rings(1,t*5,radius,.62+.38*p)
        elif start in (1995,2111,2255):
            self.observe(n,start)
        elif start in (2371,2487):
            a=ease(n,2487,2501)
            b=2385 if start==2371 else 2501
            dt=n-b
            self.glow(0,.19,AMBER,.2,1.3)
            self.sprite('ring',0,.21,.376+.26*(1-ease(n,2371,2385)),1,AMBER)
            self.sprite('pause',0,.21,.345*ease(n,2371,2385)+.083*crest(n-2385),1-a,AMBER)
            self.sprite('lock',0,.21,.32*a+.075*crest(n-2501),1,WHITE)
            theta=math.tau*ease(dt,0,87)
            self.light(.366*math.cos(theta),.21+.366*math.sin(theta),AMBER,.027+.022*pulse(dt,29,58,87))
            self.wave(0,.21,dt,AMBER,.51)
            self.wave(0,.21,dt-58,AMBER,.4,.54)
            if start==2487:
                self.wave(0,.21,n-2617,WHITE,.56,.64)
            self.land('sensitive' if start==2371 else 'confirm',dt,0,-.451,.113,shift=-.37)
        elif start in (2640,2775,2890,3000,3130):
            self.sharing(n,start)
        elif start in (3287,3336,3382):
            j=(3287,3336,3382).index(start)
            b=(3300,3350,3396)[j]
            col=(MINT,BLUE,CORAL)[j]
            self.emblem(('check','pad','paper')[j],n-b,-.77,0,.337,col)
            self.land('recap'+str(j+1),n-b,.421,0,.16,col,shift=.6)
            self.wave(-.77,0,n-(3321,3373,3418)[j],col,.47,.69)
        elif start==3430:
            p=pulse(n,3441,3457,3526)
            self.glow(0,0,MINT,.2+.11*p,1.5)
            self.sprite('dial',0,0,.6*ease(n,3430,3441)+.078*p,1,WHITE,-.12*(1-t))
            for length,turns,col in ((.42,1.85,MINT),(.265,.53,WHITE)):
                theta=turns*math.tau*ease(n,3441,3526)
                self.draw(1,xy=(length*math.cos(theta)/2,length*math.sin(theta)/2),turn=(length/2,.112,-theta),art='line',tint=col)
            self.light(0,0,MINT,.045+.025*p)
            self.wave(0,0,n-3441,MINT,.71)
            self.wave(0,0,n-3526,MINT,.85)
        elif start==3601:
            self.glow(.82-t*1.64,.03,MINT,.21,1.59)
            self.land('timeback',n-3615,0,0,.15,shift=-.36)
        else:
            raise ValueError(start)
        self.tex['film'].build_mipmaps(max_level=6)
        self.buffers['output'].use()
        self.draw(5,art='film')
        return self.buffers['output'].read(components=4,alignment=1)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('music',type=Path)
    parser.add_argument('reference',type=Path)
    parser.add_argument('output',type=Path)
    args=parser.parse_args()
    if not args.music.is_file() or not args.reference.is_file() or args.output.exists():
        parser.error('Supply the original music, reference video and a new directory.')
    args.output.parent.mkdir(parents=True,exist_ok=True)
    export(args.music,args.reference,args.output,film_type=Crest,shots=SHOTS,version=7)
