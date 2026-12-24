"""V6: 65 seconds, with the motion and inserts cut to the supplied recording."""
import argparse
from bisect import bisect_right
import math
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageDraw

from extended_cut import END, JOIN, MIX, SEGMENTS
from impact_cut import Impact, snap
from render import INK, WHITE, MINT, card, ease
from rough_cut import FPS, write_timeline
from story_cut import BLUE, source_frames

# These are transients on the 65 s edit, not a constant-tempo grid.
SHOTS = [
    (0, False, '日常', '前奏 · 两次落字', '每天都要手动清日常？'),
    (120, False, '新活动', '换色 · 反问', '新活动来了，还得等脚本？'),
    (236, False, '苏醒', '短击', '眼罩只出现这 44 帧。'),
    (280, False, '亮相', '转正 · 落字', '护肝酱，让 AI 帮你清日常、打活动。'),
    (398, False, '请求', '星芒 · 发出', '用一句日常请求引出结果，不仿制聊天界面。'),
    (500, True, '领取', '动作起点', '保留日常领取动作和反馈，剪掉打开菜单前的等待。'),
    (580, True, '任务', '切入任务页', '展示任务状态变化。'),
    (688, True, '到账', '两次落点', '先看奖励，再看到账结果。'),
    (819, False, '活动', '手柄入场', '从日常切到新活动。'),
    (920, False, '锁定', '取景框合拢', '星芒进入焦点，下一拍直接切到操作。'),
    (1022, True, '操作', '跟随动作', '展示活动目标与第一次操作。'),
    (1131, True, '反馈', '连续短击', '保留同一关卡的操作和反馈，去掉等待。'),
    (1306, True, '成功', '结果落点', '让成功画面单独停留，再切到结算。'),
    (1384, True, '结算', '双窗展开', '对照版取自旧片，不代表新版实测。补拍只使用真实结算画面。'),
    (1497, False, '后台', '手柄转身', '游戏在独立副会话里运行。'),
    (1613, False, '键鼠', '亮底 · 点击', '主桌面的键鼠照常使用。'),
    (1747, False, '并行', '两条独立轨迹', '用图标示意两边同时运行，不模拟实机桌面。'),
    (1878, False, '你的 AI', '光轨交汇', '继续用你熟悉的 AI，客户端须支持本地 stdio MCP。'),
    (2008, False, '观察', '扫描 · 聚焦', '用取景框表示观察游戏画面。'),
    (2124, False, '点击', '目标移交', '光标移入目标并点击。'),
    (2262, False, '复核', '圆环闭合', '每次操作后重新观察结果。'),
    (2384, False, '敏感弹窗', '琥珀色 · 刹停', '遇到未知敏感弹窗，暂停操作。'),
    (2494, False, '确认', '交还控制', '敏感操作由你亲自确认。'),
    (JOIN, False, '流程', '换段 · 120 ms', '已跑通的步骤沿着光轨依次点亮。'),
    (2786, False, '保存', '光点收拢', '把跑通的流程存成活动包。'),
    (2902, False, '隐私', '锁扣合上', '活动包只分享流程，不含账号。'),
    (3018, False, '分享', '纸飞机起飞', '把活动包分享给朋友。'),
    (3162, False, '送达', '接力 · 三次点亮', '接收者在自己的电脑上核验并授权。'),
    (3306, False, '清日常', '回扣一', '日常领取。'),
    (3364, False, '打活动', '回扣二', '限时活动。'),
    (3418, False, '分享流程', '回扣三', '分享活动包。'),
    (3490, False, '时钟', '指针回转', '三次回扣收束到时间。'),
    (3614, False, '时间', '留出一句话', '把时间留给自己。'),
    (3738, False, '收标', '尾音 · 淡出', '保留产品名和英文名，最后淡至黑场。'),
]
STARTS = [row[0] for row in SHOTS] + [END]
# Ranges in the old, 30 fps video are relative to its sixth second, inclusive.
INSERTS = [(500,580,8,51), (580,688,55,116), (688,749,117,143), (749,819,144,179),
           (1022,1131,189,243), (1131,1306,244,341), (1306,1384,342,359), (1384,1497,360,419)]
# Reuse the short attacks, never the audio or timing of the 36 s mix.
ATTACK = {0:(0,129), 120:(129,246), 236:(246,290), 280:(290,405), 819:(652,739),
          1878:(1214,1343), 3018:(1489,1631), 3306:(1631,1697), 3364:(1697,1762),
          3418:(1762,1836), 3614:(1836,1968), 3738:(1968,2160)}
AMBER = (1.,.69,.32)
CAPTIONS = {'look':'看清画面', 'act':'点击目标', 'verify':'再核对结果',
            'sensitive':'遇到敏感弹窗', 'confirm':'由你亲自确认', 'privacy':'分享流程，不分享账号'}


def artwork(name):
    im = Image.new('RGBA', (720,720))
    d = ImageDraw.Draw(im)
    if name == 'focus':
        for _ in range(4):
            d.line([(100,247),(100,149),(149,100),(247,100)], 'white', 26, joint='curve')
            im = im.transpose(Image.Transpose.ROTATE_90)
            d = ImageDraw.Draw(im)
    elif name == 'pause':
        for x in (280,440):
            d.rounded_rectangle((x-38,190,x+38,530), radius=37, fill='white')
    elif name == 'lock':
        d.arc((225,75,495,388),180,360,fill='white',width=41)
        for x in (245,475):
            d.line((x,228,x,319), fill='white', width=41)
        d.rounded_rectangle((147,286,573,611),68,outline='white',width=41)
        d.ellipse((324,386,396,458),fill='white')
        d.rounded_rectangle((344,425,376,521),16,fill='white')
    elif name == 'packet':
        d.line([(480,80),(552,152),(619,219),(619,574),(560,633),(160,633),(101,574),
                (101,139),(160,80),(480,80),(480,219),(619,219)], 'white', 28,joint='curve')
        d.line([(213,448),(350,448),(350,340),(496,340)],'white',24,joint='curve')
        for x,y in ((213,448),(496,340)):
            d.ellipse((x-39,y-39,x+39,y+39),fill='white')
    elif name == 'dial':
        for j in range(60):
            x,y=math.cos(j*math.pi/30),math.sin(j*math.pi/30)
            r=291 if j%5==0 else 320
            d.line((360+r*x,360+r*y,360+340*x,360+340*y),'white',11 if j%5==0 else 5)
    return im


class Pulse(Impact):
    def __init__(self):
        super().__init__()
        self.masks = {}
        for key, text in CAPTIONS.items():
            self.load(key,card(text))
        for key in ('focus','pause','lock','packet','dial'):
            self.load(key,artwork(key))

    def insert(self, index):
        start,stop,lo,hi = next(row for row in INSERTS if row[0]<=index<row[1])
        wanted = lo+round((hi-lo)*(index-start)/(stop-start-1))
        while self.source_index < wanted:
            self.source_index += 1
            self.read_clip(2*self.source_index)
        daily = index < 819
        color = MINT if daily else BLUE
        self.glow(-.55,.05,color,.28,1.62)
        self.glow(1.,-.3,BLUE,.21,1.1)
        self.hit(index-start,color,13,.58)
        self.sprite('prizes' if daily else 'limited',0,.764,.078)
        self.sprite('archive',0,-.806,.049,tint=(.85,.89,.95))
        bump = .04*math.exp(-(index-start)/5)
        if daily:
            self.sprite('daily_clip',0,-.015,.583+.03*(index-500)/319+bump)
        else:
            split = ease(index,1376,1396)
            self.sprite('left',-.839*split,-.015,.61-.269*split+bump*(1-split))
            if index>=1384:
                self.sprite('right',.839+.94*(1-split),-.015,.341,ease(index,1383,1394))

    def contact(self,x,y,f,col):
        if 0<=f<28:
            t=f/28
            self.sprite('ring',x,y,.05+.49*(1-(1-t)**3),(1-t)**2,col)
            self.draw(6,xy=(x,y),size=.27,alpha=(1-t)**5,add=True)

    def badge(self,art,x,y,f,col,scale=.365):
        a=snap(f,16)
        self.glow(x,y,col,.19,.98)
        self.draw(2,2,(x,y),scale*(1.45-.45*a),(-.12,1.32*(1-a)+.19*math.sin(f*.045),
                  .06*math.cos(f*.04)),art,INK)

    def frame(self,index):
        i = bisect_right(STARTS,index)-1
        start,empty,*_ = SHOTS[i]
        f = index-start
        span = STARTS[i+1]-start
        t = f/span
        if start in ATTACK:
            lo,hi=ATTACK[start]
            return super().frame(lo+f*(hi-lo-1)/(span-1))
        self.buffers['film'].use()
        self.prog['b'].value=index/23.
        self.draw(0,1 if start in (1613,2786) else 4)
        if empty:
            self.insert(index)
        elif start==398:
            self.glow(-.7+1.4*t,0,MINT,.2,1.36)
            release=ease(f,85,102)
            self.sprite('stars',2.1*release,.29+.93*release,.19*snap(f),1,MINT,.36*(1-t))
            self.punch('prompt',f-4,-.157,.114,side=-.52)
            self.connect(-1.18,-1.18+2.36*ease(f,15,52),-.405,MINT)
            self.contact(1.18,-.405,f-52,MINT)
        elif start==920:
            a=snap(f,16)
            x=-.72+1.44*ease(f,13,60)
            self.glow(x,0,BLUE,.34,1.3)
            self.sprite('stars',x,0,.18+.06*ease(f,58,74),1,MINT,.78*t)
            self.sprite('focus',x,0,.49+.43*(1-a)+.16*(1-ease(f,57,70)),1,WHITE,.25*(1-a))
            self.contact(x,0,f-62,MINT)
        elif start in (1497,1613):
            dark=start==1497
            side=-1 if dark else 1
            c=BLUE if dark else (.19,.31,.76)
            self.badge('pad' if dark else 'mouse',side*.887,.02,f,c,.44)
            self.punch('desktop1' if dark else 'desktop2',f-8,0,.116,WHITE if dark else INK,-side*.557,-side*.62)
            if dark:
                self.hit(f,BLUE,19)
            else:
                self.contact(.885,.16,f-47,c)
                self.contact(.885,.16,f-76,c)
        elif start==1747:
            for side,art,col in ((-1,'pad',BLUE),(1,'arrow',MINT)):
                x=side*.83*snap(f,17)
                y=.205*math.sin(t*6+side*.94)
                self.glow(x,y,col,.25,.86)
                self.sprite('ring',x,0,.562,.26,col)
                self.sprite(art,x+.135*math.cos(6*t+side),y,.33 if side<0 else .194,1,col,.18*math.sin(7*t+side))
                for j in (31,76):
                    self.contact(x,-.562,f-j-side*8,col)
                self.light(x+.562*math.cos(t*6.28*side),.562*math.sin(t*6.28*side),col,.028)
        elif start in (2008,2124,2262):
            # One continuous camera path: framing marks become a target, then a check.
            k=index-2008
            x=-.79+.79*ease(k,0,34)+.66*ease(k,64,111)-.66*ease(k,211,257)
            y=.178+.21*math.sin(math.pi*ease(k,64,111))
            self.glow(x,y,MINT,.31,1.17)
            self.sprite('focus',x,y,.472+.45*(1-snap(k,17)),1-ease(k,108,129),MINT)
            self.sprite('stars',x,y,.158+.052*math.sin(k*.054),1-ease(k,110,128),WHITE,.62*t if start==2008 else .62)
            u=ease(k,97,130)
            self.sprite('ring',x,y,.276+.111*ease(k,238,263),u,MINT)
            if k>=100:
                self.sprite('dot',x,y,.063,u*(1-ease(k,212,236)),MINT)
                move=ease(k,117,186)
                self.sprite('arrow',x+.083-1.65*(1-move),y-.115-.355*(1-move),.18-.042*math.exp(-((k-188)/6)**2),1-ease(k,203,222))
                self.contact(x,y,k-188,WHITE)
            if k>=244:
                self.sprite('check',x,y,.454*snap(k-244,16),1,MINT)
                theta=math.tau*ease(k,254,366)
                self.light(x+.378*math.cos(theta),y+.378*math.sin(theta),MINT,.028*ease(k,254,264))
                self.contact(x,y,k-254,MINT)
            self.punch({2008:'look',2124:'act',2262:'verify'}[start],f,-.526,.106,side=.32)
        elif start in (2384,2494):
            k=index-2384
            a=ease(k,99,118)
            self.glow(.0,.19,AMBER,.21,1.3)
            self.sprite('ring',0,.21,.376+.4*(1-snap(k,16)),1,AMBER)
            self.sprite('pause',0,.21,.345,1-a,AMBER)
            self.sprite('lock',0,.21,.32*a,1,WHITE)
            theta=math.tau*(ease(k,11,86)+ease(k,110,233))
            self.light(.366*math.cos(theta),.21+.366*math.sin(theta),AMBER,.033*ease(k,11,19))
            self.punch('sensitive' if start==2384 else 'confirm',f,-.451,.113,side=-.37)
            self.hit(f,AMBER,20,.66)
        elif start==JOIN:
            collapse=ease(f,115,146)
            for j,at in enumerate((4,32,61)):
                if f<at: continue
                x=(j-1)*.83*(1-collapse)
                if j:
                    self.connect(x-.83*(1-collapse),x-.83*(1-collapse)*(1-ease(f,at,at+10)),.21,MINT)
                self.glow(x,.21,MINT,.27,.54)
                self.sprite('ring',x,.21,.20*snap(f-at),1,MINT)
                self.sprite(('focus','arrow','check')[j],x,.21,.144*snap(f-at),1-collapse)
                self.contact(x,.21,f-at,MINT)
            self.punch('steps',f,-.425,.114,side=-.41)
            self.draw(6,xy=(0,.21),size=.48,alpha=collapse,add=True)
        elif start==2786:
            self.shadow(0,-.304,.62,.066,.23)
            self.badge('packet',0,.188,f,BLUE,.374)
            self.punch('store',f-6,-.54,.136,INK,side=.52)
        elif start==2902:
            self.glow(0,.22,BLUE,.31,1.54)
            self.sprite('lock',0,.21,(.36+.034*t)*snap(f,14),1,MINT,.12*math.sin(math.tau*t))
            self.contact(0,.22,f-29,MINT)
            self.punch('privacy',f-5,-.409,.108,side=-.45)
        elif start==3162:
            for j,at in enumerate((28,86,117)):
                x=(j-1)*.94
                self.glow(x,0,BLUE,.18,.79)
                self.sprite('ring',x,0,.28,.55,MINT)
                self.sprite('check',x,0,.28*snap(f-at,13),1,MINT)
                self.contact(x,0,f-at,MINT)
            x=-2.2+1.26*ease(f,0,28)+.94*ease(f,28,86)+.94*ease(f,86,117)+1.4*ease(f,117,144)
            self.sprite('paper',x,.43+.18*math.sin(2.8*math.pi*t),.153,roll=.34+.18*math.sin(9*t))
        elif start==3490:
            self.glow(0,0,MINT,.19,1.5)
            self.sprite('dial',0,0,.625+.45*(1-snap(f,19)),1,WHITE,-.12*(1-t))
            for length,turns,col in ((.42,1.85,MINT),(.265,.53,WHITE)):
                theta=turns*math.tau*ease(f,0,112)
                self.draw(1,xy=(length*math.cos(theta)/2,length*math.sin(theta)/2),turn=(length/2,.112,-theta),art='line',tint=col)
            self.light(0,0,MINT,.045)
            self.hit(f-112,MINT)
        else:
            raise ValueError(start)
        self.tex['film'].build_mipmaps(max_level=6)
        self.buffers['output'].use()
        self.draw(5,art='film')
        return self.buffers['output'].read(components=4,alignment=1)


def export(music,reference,out,*,film_type=Pulse,shots=SHOTS,version=6):
    starts=[row[0] for row in shots]+[END]
    stem=f'Night-Shift-V{version}'
    # One render feeds both encoders. Cut on IDRs so prediction cannot bleed into black.
    ranges=[]
    for i,(start,empty,*_) in enumerate(shots):
        if empty:
            if ranges and ranges[-1][1]==start:
                start=ranges.pop()[0]
            ranges.append((start,starts[i+1]))
    blank='+'.join(f'between(n,{a},{b-1})' for a,b in ranges)
    keys='+'.join(f'eq(n,{n})' for pair in ranges for n in pair)
    graph=("[0:v]vflip,scale=out_color_matrix=bt709,format=yuv420p,split=2[ref][clean];"
           f"[clean]drawbox=color=black:t=fill:enable='{blank}'[master]")
    base=['ffmpeg','-nostdin','-v','error','-n','-threads','1','-filter_threads','1']
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        dest=Path(tmp)
        cmd=base+['-filter_complex_threads','1','-f','rawvideo','-s','1920x1080','-pix_fmt','rgba',
                  '-r',str(FPS),'-i','-','-filter_complex',graph]
        for stream in ('master','ref'):
            cmd+=['-map',f'[{stream}]','-threads','3','-c:v','libx264','-preset','veryfast','-tune','zerolatency',
                  '-crf','16','-pix_fmt','yuv420p','-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709',
                  '-forced-idr','1','-force_key_frames','expr:'+keys,str(dest/(stream+'.mp4'))]
        film=film_type()
        with source_frames(reference) as frames, subprocess.Popen(cmd,stdin=subprocess.PIPE) as enc:
            film.reference=frames
            for i in range(END):
                enc.stdin.write(film.frame(i))
            enc.stdin.close()
            if enc.wait() or film.ctx.error!='GL_NO_ERROR' or film.source_index!=419:
                raise RuntimeError(f'Incomplete V{version} render')
        audio=dest/'mix.m4a'
        subprocess.run(base+['-i',str(music),'-vn','-af',MIX,'-c:a','aac','-ar','48000','-b:a','256k',str(audio)],check=True)
        for stream,name in [('master',stem+'.mp4'),('ref',stem+'-review.mp4')]:
            subprocess.run(base+['-i',str(dest/(stream+'.mp4')),'-i',str(audio),'-map','0:v','-map','1:a',
                                 '-c','copy','-movflags','+faststart',str(dest/name)],check=True)
            (dest/(stream+'.mp4')).unlink()
        audio.unlink()
        write_timeline(dest/(stem+'.mp4'),dest,shots,END,SEGMENTS,version)
        out.mkdir()
        for file in dest.iterdir():
            file.replace(out/file.name)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('music',type=Path)
    parser.add_argument('reference',type=Path)
    parser.add_argument('output',type=Path)
    args=parser.parse_args()
    if not args.music.is_file() or not args.reference.is_file() or args.output.exists():
        parser.error('Supply the original music, reference video and a new directory.')
    args.output.parent.mkdir(parents=True,exist_ok=True)
    export(args.music,args.reference,args.output)
