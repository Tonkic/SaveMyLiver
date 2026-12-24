"""Music-led V2 assembly. The source and exported media stay outside version control."""
import argparse
import csv
import json
import math
import subprocess
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

from render import Film, HERE, INK, WHITE, card, ease

FPS = 60
SOURCE = 204.1
END = 2280
# Markers measured on the supplied recording; do not derive these from a fixed BPM.
# Frame, empty video, shot, musical cue, edit note.
SHOTS = [
    (0, False, '眼罩', '密集低鼓 · 约 128 BPM', '从金属边缘拉到正面，眼罩从横线亮成笑眼。'),
    (229, False, '图标', '第二组重音', '图标转正。留出一拍看清角色，最后沿光轨转出。'),
    (455, False, '游戏日常', '低频退去', '画面静下来，只留「游戏日常」与缓慢掠过的光。'),
    (681, False, '交给 AI', '中高频起音变密', '换亮底，星芒靠近文字。下一次低鼓直接切入真实画面。'),
    (875, True, '发出任务', '低鼓回归', '录一条真实请求：从已经输入的短句开始，发送后保留任务被接收的反馈。不要出现账号。'),
    (1083, True, '桌面并行', '连续鼓点 · 约 126 BPM', '同一屏保留主桌面和副会话。鼠标在主桌面继续编辑，游戏在另一侧推进；不要用两段拼成假并行。'),
    (1315, False, '纸飞机', '低频加厚', '一架折纸飞机从左下划向右上。用飞出动作引出真实分享操作。'),
    (1560, True, '分享实录', '尾奏前的密集重音', '从已审阅的活动包详情开始，录下实际导出动作，最后停在文件生成结果。隐去路径和个人信息。'),
    (1851, False, '收标', '最后一次低鼓 → 余音', '图标、中文名和英文名依次落稳，随原曲自然淡出。'),
]


def plane():
    """One continuous folded sheet, with satin highlights along the folds."""
    w, h = 1500, 960
    y, x = np.mgrid[:h, :w].astype('f')
    x /= w
    y /= h
    im = Image.new('RGBA', (w,h))
    tip = (1448, 50)
    for poly, low, high, offset in [
        ([(510,565),(516,909),(819,682),tip], (27,39,94), (141,171,246), .08),
        ([(516,909),(665,573),tip], (79,92,178), (175,199,252), .44),
        ([(38,339),(514,568),tip], (84,108,201), (241,255,255), .12),
        ([(666,571),(1148,835),tip], (85,81,183), (200,246,255), .36),
    ]:
        mask = Image.new('L', im.size)
        d = ImageDraw.Draw(mask)
        d.polygon(poly, 255)
        k = (.5+.48*np.cos(4.6*x+3*y-offset*7))[:,:,None]
        sheen = np.exp(-((x+y*.51-.75-offset*.35)*7)**2)[:,:,None]
        rgb = np.array(low)*(1-k)+np.array(high)*k+sheen*[73,51,65]
        im.paste(Image.fromarray(np.clip(rgb,0,255).astype('uint8')), mask=mask)
        ImageDraw.Draw(im).line(poly+[poly[0]], (240,250,255,245), 4, joint='curve')
    return im


class Assembly(Film):
    def __init__(self):
        super().__init__(1920,1080)
        self.load('paper', plane())
        self.load('daily', card('游戏日常'))
        self.load('ai', card('交给 AI'))
        self.black = bytes(1920*1080*4)

    def frame(self, index):
        if 875 <= index < 1315 or 1560 <= index < 1851:
            return self.black
        if index < 455:
            # Mark the actual intro hits; map the original visor and icon onto them.
            beat = np.interp(index, [0,59,115,172,229,300,328,455], [0,2,4,6,8,10.5,11.5,16])
            return super().frame(float(beat)*24)
        self.buffers['film'].use()
        self.prog['b'].value = index/28.5
        fade = 1.
        if index < 681:
            t = (index-455)/226
            self.draw(0,4)
            self.draw(4, xy=(-1.4+t*2.9,-.22), turn=(1.5,.59,0), tint=(.16,.28,.62), alpha=.55, add=True)
            self.draw(4, xy=(1.28-1.45*t,.24), turn=(1.65,.88,0), tint=(.39,.11,.29), alpha=.58, add=True)
            intro = ease(t,0,.19)
            self.sprite('daily',0,-.12*(1-intro),.32+.21*(1-intro)+.033*t,intro)
            fade = 1-ease(t,.92,1)
        elif index < 875:
            t = (index-681)/194
            self.draw(0,1)
            a = ease(t,0,.23)
            self.sprite('ai',0,-.108-.15*(1-a),.32+.03*t,a,INK)
            hit = max(math.exp(-((index-f)/6)**2) for f in (766,795,823,852))
            self.sprite('stars',0,.36+.038*math.sin(6*t),(.18+.032*hit)*a,1,(.34,.38,.91),.43*(1-a))
        elif index < 1560:
            t = (index-1315)/245
            self.draw(0,1)
            a, depart = ease(t,0,.29), ease(t,.69,1)
            x = -.075-2.24*(1-a)+2.6*depart+.062*math.sin(t*8)
            y = .199-.86*(1-a)+.93*depart+.056*math.sin(t*8)
            self.shadow(x,-.264,.64,.054,.135*(1-depart))
            self.sprite('paper',x,y,.403+.046*math.cos(5*t),roll=.31*(1-a)-.27*depart-.06*math.cos(t*9))
            self.sprite('share',0,-.568,.107,ease(t,.16,.36)*(1-ease(t,.72,.96)),INK)
        else:
            t = (index-1851)/429
            self.draw(0,4)
            a = ease(t,0,.19)
            self.draw(2,1,(0,.24*a),.35+.34*(1-a),(-.16*(1-a),-1.24*(1-a),.12*(1-a)),tint=INK)
            self.label('title',(t-.105)*7,-.35,.155,WHITE)
            self.label('sub',(t-.19)*7,-.589,.075,(.76,.84,.95))
            self.draw(6,xy=(.3,.51),size=.14,alpha=math.exp(-((t-.39)/.056)**2),add=True)
            fade = 1-ease(t,.69,.975)
        self.tex['film'].build_mipmaps(max_level=6)
        self.buffers['output'].use()
        self.draw(5,art='film',alpha=max(.00001,fade))
        return self.buffers['output'].read(components=4,alignment=1)


def export(source, out):
    # Maintain the full continuous phrase. Gain compensates for the quiet capture.
    trim = f'atrim=start={SOURCE}:duration={END/FPS},asetpts=PTS-STARTPTS,afade=t=in:d=0.028,volume=19dB'
    export_cut(source, out, Assembly(), SHOTS, END, [(0, SOURCE)], trim, 2)


def export_cut(source, out, film, shots, end, segments, audio_filter, version):
    """Write an MP4 and the review files from the same frame and source markers."""
    out.mkdir(parents=True, exist_ok=False)
    movie = out/f'Night-Shift-V{version}.mp4'
    cmd = ['ffmpeg','-nostdin','-loglevel','error','-n']
    with subprocess.Popen(cmd+['-f','rawvideo','-s','1920x1080','-pix_fmt','rgba','-r',str(FPS),'-i','-',
            '-i',str(source),'-map','0:v','-map','1:a:0','-af',audio_filter,'-vf','vflip,scale=out_color_matrix=bt709',
            '-c:v','libx264','-crf','16','-preset','fast','-pix_fmt','yuv420p','-colorspace','bt709',
            '-color_primaries','bt709','-color_trc','bt709','-c:a','aac','-ar','48000','-b:a','256k',
            '-movflags','+faststart',str(movie)],stdin=subprocess.PIPE) as enc:
        for frame in range(end):
            enc.stdin.write(film.frame(frame))
    if enc.returncode:
        raise RuntimeError('Video encoding failed')
    write_timeline(movie, out, shots, end, segments, version)


def write_timeline(movie, out, shots, end, segments, version):
    """Build the shot sheet and waveform from the final encode, including offline renders."""
    cmd = ['ffmpeg','-nostdin','-loglevel','error','-threads','1']
    pcm = subprocess.check_output(cmd+['-i',str(movie),'-vn','-ar','12000','-ac','1','-f','f32le','-'])
    samples = np.frombuffer(pcm,'<f4')[:end*12000//FPS]
    if len(samples) != end*12000//FPS:
        raise ValueError('Music is too short for this cut')
    peaks = np.max(np.abs(samples.reshape(end//2,-1)),axis=1)
    markers = []
    with (out/'shots.csv').open('w',encoding='utf-8-sig',newline='') as f:
        writer = csv.writer(f)
        writer.writerow(['镜头','画面','起帧','出帧（不含）','片内入点秒','片内出点秒','原曲入点秒','原曲出点秒','听感标志','素材要求'])
        for i,(start,empty,name,cue,note) in enumerate(shots):
            stop = shots[i+1][0] if i+1<len(shots) else end
            frame, origin = next(seg for seg in reversed(segments) if seg[0] <= start)
            offset = origin-frame/FPS
            writer.writerow([name,'待实录' if empty else '动画',start,stop,*[f'{s:.3f}' for s in
                             (start/FPS,stop/FPS,offset+start/FPS,offset+stop/FPS)],cue,note])
            markers.append(dict(start=start,stop=stop,empty=empty,name=name,cue=cue,note=note,offset=offset))
    template = (HERE/'timeline.html').read_text(encoding='utf8')
    data = dict(shots=markers,version=version,fps=FPS,end=end,wave=(255*peaks/peaks.max()).astype(int).tolist())
    (out/'index.html').write_text(template.replace('/*DATA*/null',json.dumps(data,ensure_ascii=False)),encoding='utf8')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('music', type=Path, help='Local, original full-length MP3 for this edit')
    parser.add_argument('output', type=Path, help='New output directory')
    args = parser.parse_args()
    if not args.music.is_file() or args.output.exists():
        parser.error('Supply the original track and a new output directory.')
    export(args.music, args.output)
