"""V3: ease into the opening phrase and join the last refrain before its downbeat."""
import argparse
from bisect import bisect_right
import math
from pathlib import Path

from render import INK, WHITE, MINT, ease
from rough_cut import Assembly, FPS, export_cut

END = 65 * FPS
JOIN = 44 * FPS
SEGMENTS = [(0, 1.4), (JOIN, 220.15)]
# Source markers refer to the centre of the overlap. Finish the dissolve before
# the next transient (220.23 s), so it is not doubled by the earlier kick.
MIX = (
    'asplit=2[a][b];'
    '[a]atrim=start=1.4:end=45.46,asetpts=PTS-STARTPTS[head];'
    '[b]atrim=start=220.09:end=241.15,asetpts=PTS-STARTPTS[tail];'
    '[head][tail]acrossfade=d=0.12:c1=qsin:c2=qsin,'
    'afade=t=in:d=2.4:curve=qsin,afade=t=out:st=63.3:d=1.7,volume=18dB'
)
SHOTS = [
    (0, False, '微光', '原曲前奏 · 轻入', '从暗处跟随一线反光，先看清眼罩的金属边缘。'),
    (237, False, '苏醒', '旋律逐渐明亮', '延续同一镜头，眼罩亮起，缓慢拉远。'),
    (471, False, '笑眼', '低频渐近', '露出完整轮廓。笑眼眨一次，镜头稍停。'),
    (734, False, '亮相', '第一组低鼓', '图标从侧面轻转到正面，光轨随后出现。'),
    (1001, False, '日常', '鼓声变轻', '暗底留出空间，引出「游戏日常」。'),
    (1201, False, '交给 AI', '短促起音', '星芒跟随节奏轻动，下一拍落到实录。'),
    (1407, True, '发任务', '低鼓再现', '保留发送前的短句、任务接收反馈和开始执行的画面，隐去个人信息。'),
    (1850, False, '桌面', '鼓组展开', '「桌面，留给你」承接任务与并行操作。'),
    (2095, True, '并行', '连续重拍', '同屏展示主桌面继续编辑、副会话推进游戏。不要用两段视频拼成假并行。'),
    (JOIN, False, '分享', '原曲拼接 · 120 ms 交叉淡化', '在鼓点前切到尾段。纸飞机从左下飞出，带入活动包分享。'),
    (2864, True, '导出', '低频加厚', '从已审阅活动包的详情开始，展示导出及结果。遮住账号和本机路径。'),
    (3237, False, '回望', '鼓点渐疏', '眼罩重新出现，笑眼慢慢合上，呼应片头。'),
    (3528, False, '收标', '最后一击 → 余音', '图标和产品名依次落稳，随音乐淡出。'),
]
STARTS = [s[0] for s in SHOTS]


class Extended(Assembly):
    def opening(self, second):
        # Keep camera travel continuous over the first three storyboard markers.
        pan = ease(second, 0, 6.9)
        reveal = ease(second, 2.8, 9.2)
        blink = ease(second, 9.3, 11.7)
        self.prog['b'].value = -.95 + 2.05*ease(second, 1.6, 5.7) + 3.9*reveal + 1.25*blink
        self.draw(0,4)
        self.draw(4, xy=(-1.3+pan*2.05,.17), turn=(1.08,.58,0),
                  tint=(.075,.28,.39), alpha=.38*(1-reveal), add=True)
        self.draw(2,0,(1.6*(1-pan),.43*(1-reveal)+.05),
                  2.58-1.83*reveal+.025*blink,
                  (.14-.21*reveal, -.62+.69*pan, -.16+.22*reveal))
        return .035+.965*ease(second,0,4.55)

    def frame(self, index):
        shot = bisect_right(STARTS,index)-1
        start, empty, *_ = SHOTS[shot]
        if empty:
            return self.black
        stop = STARTS[shot+1] if shot+1 < len(SHOTS) else END
        t = (index-start)/(stop-start)
        if start == JOIN:
            return super().frame(1315+t*245)
        if start == 3528:
            return super().frame(1851+t*429)
        self.buffers['film'].use()
        self.prog['b'].value = index/29.
        fade = 1.
        if start < 734:
            fade = self.opening(index/FPS)
        elif start == 734:
            self.draw(0,4)
            a = ease(t,0,.34)
            out = ease(t,.87,1)
            orbit = ease(t,.1,.45)*(1-out)
            self.rings(0,t*5,1.22,orbit)
            self.draw(2,1,(0,.03*math.sin(t*6.28)),.56+.1*(1-a)-.06*out,
                      (.09*math.sin(t*5),.96*(1-a)+.18*math.cos(t*5),.1*math.cos(t*5)),tint=INK)
            self.rings(1,t*5,1.22,orbit)
            fade = 1-.91*out
        elif start in (1001,1201,1850):
            name = {1001:'daily', 1201:'ai', 1850:'desktop'}[start]
            self.draw(0,4)
            self.draw(4,xy=(1.2-2.5*t,.03),turn=(1.75,.76,0),tint=(.17,.14,.41),alpha=.66,add=True)
            a = ease(t,0,.22)
            h = .202 if name == 'desktop' else .248
            self.sprite(name,0,(-.105 if name=='ai' else 0)-.09*(1-a),h*(1+.08*t),a,WHITE)
            if name == 'ai':
                self.sprite('stars',0,.255,.134+.012*math.sin(t*19),a,MINT,.23*(1-a))
            fade = 1-.96*ease(t,.86,1)
        elif start == 3237:
            self.prog['b'].value = 4.5-3.52*ease(t,.36,.88)
            self.draw(0,4)
            self.draw(2,0,(0,.052),.72-.1*ease(t,0,1),(.05,-.24+.31*ease(t,0,.9),.03))
            fade = ease(t,0,.18)*(1-.86*ease(t,.84,1))
        self.tex['film'].build_mipmaps(max_level=6)
        self.buffers['output'].use()
        self.draw(5,art='film',alpha=max(.00001,fade))
        return self.buffers['output'].read(components=4,alignment=1)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('music', type=Path, help='Full-length original recording')
    parser.add_argument('output', type=Path, help='New directory for MP4, CSV and review page')
    args = parser.parse_args()
    if not args.music.is_file() or args.output.exists():
        parser.error('Supply the original track and a new output directory.')
    export_cut(args.music, args.output, Extended(), SHOTS, END, SEGMENTS, MIX, 3)
