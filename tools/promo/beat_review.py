"""Visual timing proof for the shared V6/V7 mix. No retiming or added audio."""
import argparse
from bisect import bisect_right
import csv
import math
from pathlib import Path
import subprocess

import numpy as np
from PIL import Image, ImageDraw, ImageFont

FPS, N = 60, 3900
# Beat index and frame, fitted to recurring spectral attacks on the V6 mix.
# The edit at 44 s resets the phase. The last phrase slows into a free release.
ANCHORS = [(0,4.0),(8,237.9),(16,471.5),(24,704.0),(25,732.8),(33,965.0),
           (49,1429.1),(65,1892.8),(90,2617.1),(91,2645.1),(101,2932.5),
           (114,3307.3),(116,3366.0),(118,3426.3),(119,3457.7),(120,3491.1),(121,3526.8)]
BG, AXIS, FAINT = '#0a101c', '#253144', '#93a6be'
ICE, MINT, GOLD, PINK = '#f1f5ff', '#52efd1', '#ffac44', '#f881ae'
STEP, HALF = 7, 666
FF = ['ffmpeg','-nostdin','-v','error','-xerror','-threads','2','-filter_threads','1']


def analyze(movie):
    audio = subprocess.check_output(FF+['-i',str(movie),'-vn','-ac','1','-ar','12000','-f','f32le','-'])
    x = np.frombuffer(audio,'<f4')[:N*200]
    if len(x)!=N*200:
        raise ValueError('Expected the complete V6 soundtrack')
    # Locate repetitions of the clean kick near 31.55 s by low-band correlation.
    # The template starts 160 samples before the initial attack, not at its bass peak.
    spectrum = np.fft.rfft(x)
    spectrum[165*65:] = 0
    template = np.fft.irfft(spectrum)[1892*200:1904*200]
    score = np.fft.irfft(spectrum*np.fft.rfft(template,len(x)).conj()) / (template@template)
    maxima = np.flatnonzero((score>.33)&(score>np.roll(score,1))&(score>=np.roll(score,-1)))
    hits = []
    for i in maxima[np.argsort(-score[maxima])]:
        if all(abs(i-j)>2200 for j in hits):
            hits.append(int(i))
    kicks = sorted(round((i+160)/200) for i in hits)
    if not kicks or len(kicks)<40:
        raise ValueError('No reliable match for the V6 kick pattern')
    # Gray trace: broadband spectral flux, including sounds other than drums.
    win = np.lib.stride_tricks.sliding_window_view(np.pad(x,192),384)[::50]
    mag = np.log1p(3*np.abs(np.fft.rfft(win*np.hanning(384).astype('f'))))
    flux = np.maximum(0,np.diff(mag,axis=0)).mean(1).reshape(N,4).max(1)
    # The pink trace is measured before adding any part of the timing overlay.
    raw = subprocess.check_output(FF+['-i',str(movie),'-an','-vf','scale=192:108:flags=area,format=gray',
                                       '-fps_mode','passthrough','-f','rawvideo','-'])
    luma = np.frombuffer(raw,'u1').reshape(N,-1)
    motion = np.zeros(N)
    for a in range(1,N,120):
        motion[a:a+120] = np.abs(np.diff(luma[a-1:a+120].astype('i2'),axis=0)).mean(1)
    beat_numbers, positions = zip(*ANCHORS)
    grid = np.interp(np.arange(beat_numbers[-1]+1),beat_numbers,positions)
    bpm = 3600/np.gradient(grid)
    # Do not interpret the splice itself as a sudden tempo change.
    bpm[90:92] = (bpm[89],bpm[92])
    return np.rint(grid).astype(int).tolist(),bpm,kicks,flux,motion


def font(size,face='consolab'):
    return ImageFont.truetype('C:/Windows/Fonts/'+face+('.ttc' if face=='msyhbd' else '.ttf'),size)


def ruler(shots,beats,kicks,flux,motion):
    strip = Image.new('RGB',(N*STEP+2*HALF,162),BG)
    d = ImageDraw.Draw(strip)
    for y in (80,143):
        d.line((0,y,strip.width,y),AXIS,1)
    for f in beats:
        x = HALF+f*STEP
        d.line((x,16,x,142),'#1a4849',2)
        d.line((x,16,x,79),MINT,3)
    for f,level in enumerate(flux):
        x = HALF+f*STEP
        height = max(1,round(46*min(1,level/.21)**.74))
        d.rectangle((x-2,78-height,x+2,78),'#74859f')
    for f in kicks:
        x = HALF+f*STEP
        d.line((x,19,x,79),GOLD,5)
        d.polygon([(x-10,9),(x+10,9),(x,22)],GOLD)
    curve = [(HALF+i*STEP,141-round(48*min(1,math.log1p(m)/math.log(48)))) for i,m in enumerate(motion)]
    d.line(curve,PINK,3,joint='curve')
    small = font(19,'msyhbd')
    for f,name in shots:
        x = HALF+f*STEP
        d.line((x,86,x,145),ICE,2)
        d.polygon([(x-6,147),(x+6,147),(x,137)],ICE)
        d.text((x+8,87),name,fill=ICE,font=small,stroke_width=2,stroke_fill=BG)
    return strip


def plate():
    im = Image.new('RGB',(1920,162),BG)
    d = ImageDraw.Draw(im)
    for x in (270,1650):
        d.line((x,22,x,140),AXIS,2)
    d.text((202,48),'BPM',font=font(24),fill=MINT,anchor='mm')
    cjk = font(21,'msyhbd')
    for x,y,label,col in [(1681,36,'拍线',MINT),(1798,36,'底鼓',GOLD),
                          (1681,83,'起音','#95a7c3'),(1798,83,'分镜',ICE)]:
        d.rounded_rectangle((x,y-10,x+7,y+10),3,fill=col)
        d.text((x+19,y),label,fill=ICE,font=cjk,anchor='lm')
    d.line([(1680,129),(1690,129),(1697,115),(1706,129),(1715,129)],PINK,3)
    d.text((1727,126),'画面变化',font=cjk,fill=PINK,anchor='lm')
    return im


def ripple(age,drum):
    # A 918 x 144 strip becomes a 144 x 918 side rail after rotation.
    rail = Image.new('RGB',(1836,288),'#070c15')
    d = ImageDraw.Draw(rail,'RGBA')
    c = (255,172,68) if drum else (82,239,209)
    t = min(1,age/(18 if drum else 13))
    y = 144
    d.line((165,y,1670,y),(49,66,86,130),2)
    for i in range(13,0,-1):
        r = i*12
        d.ellipse((918-r,y-r,918+r,y+r),fill=(*c,round(13*(1-t)**2)))
    for lag in (0,.21):
        if lag<=t<1:
            u = (t-lag)/(1-lag)
            r = 25+(112 if drum else 74)*(1-(1-u)**2)
            d.ellipse((918-r,y-r,918+r,y+r),outline=(*c,round(255*(1-u)**1.4)),width=7 if drum else 4)
    r = 8+(29 if drum else 17)*(1-t)**3
    d.ellipse((918-r,y-r,918+r,y+r),fill=(*c,round(220*(1-t)+35)))
    if t<.11:
        d.ellipse((907,y-11,929,y+11),fill=ICE)
    return rail.resize((918,144),Image.Resampling.LANCZOS)


def frames(shots,beats,bpm,kicks,flux,motion):
    strip = ruler(shots,beats,kicks,flux,motion)
    base = plate()
    big,mono = font(48),font(23)
    rails = {(age,hit):ripple(age,hit) for age in range(19) for hit in (False,True)}
    # Keep every grid line, but do not flash twice for a nearby measured attack.
    grid_only = [b for b in beats if all(abs(b-k)>2 for k in kicks)]
    for f in range(N):
        ib,ik = bisect_right(beats,f)-1,bisect_right(kicks,f)-1
        ip = bisect_right(grid_only,f)-1
        pulse = f-grid_only[ip] if ip>=0 else 999
        drum = f-kicks[ik] if ik>=0 else 999
        hit = drum<18 and drum<pulse
        age = min(18,drum if hit else pulse)
        bar = base.copy()
        bar.paste(strip.crop((f*STEP,0,f*STEP+2*HALF,162)),(960-HALF,0))
        d = ImageDraw.Draw(bar,'RGBA')
        color = GOLD if hit else MINT if age<12 else ICE
        d.rectangle((956,0,964,161),(255,255,255,59))
        d.line((960,0,960,161),ICE,2)
        d.polygon([(949,0),(971,0),(960,14)],color)
        d.polygon([(949,161),(971,161),(960,147)],color)
        if age<12:
            r = int(10+43*(1-(1-age/12)**2))
            d.ellipse((960-r,80-r,960+r,80+r),outline=(255,172,68,255-20*age) if hit else (82,239,209,245-20*age),width=4)
        tempo = f'{bpm[max(0,ib)]:.1f}' if f<=beats[-1] else '—'
        d.text((95,46),tempo,font=big,fill=MINT,anchor='mm')
        d.text((133,96),f'{f//3600:02}:{f//60%60:02}.{round(f%60*1000/60):03}',font=mono,fill=ICE,anchor='mm')
        d.text((133,128),f'F {f:04} / 3900',font=mono,fill=FAINT,anchor='mm')
        pack = Image.new('RGB',(1920,306))
        pack.paste(bar,(0,0))
        pack.paste(rails[age,hit],(0,162))
        yield pack.tobytes()


def export(folder,out,version=6):
    movie = folder/f'Night-Shift-V{version}-review.mp4'
    with (folder/'shots.csv').open(encoding='utf-8-sig') as stream:
        shots = [(int(row[2]),row[0]) for row in list(csv.reader(stream))[1:]]
    if len(shots)!=34 or shots[-1][0]!=3738:
        raise ValueError('Expected the unmodified V6 or V7 shot sheet')
    data = analyze(movie)
    print('Beat grid:',len(data[0]),'kicks:',len(data[2]),'frames:',data[2],flush=True)
    graph = ('[0:v]split[bar][wing];[bar]crop=1920:162:0:0,format=yuv420p[b];'
             '[wing]crop=918:144:0:162,transpose=clock,format=yuv420p,split[l][r];'
             '[1:v]scale=1632:918:flags=lanczos,setsar=1[video];'
             '[l][video][r]hstack=inputs=3:shortest=1[upper];[upper][b]vstack=shortest=1[out]')
    cmd = FF+['-n','-filter_complex_threads','2','-f','rawvideo','-pix_fmt','rgb24','-s','1920x306',
              '-r',str(FPS),'-i','-','-i',str(movie),'-filter_complex',graph,'-map','[out]','-map','1:a:0',
              '-c:a','copy','-c:v','libx264','-threads','4','-preset','veryfast','-crf','16','-pix_fmt','yuv420p',
              '-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709','-movflags','+faststart',str(out)]
    with subprocess.Popen(cmd,stdin=subprocess.PIPE) as process:
        for frame in frames(shots,*data):
            process.stdin.write(frame)
    if process.returncode:
        raise RuntimeError('Timing proof encode failed')


if __name__=='__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folder',type=Path,help='Directory with the review movie and shots.csv')
    parser.add_argument('--version',type=int,choices=(6,7),default=6)
    parser.add_argument('out',type=Path,help='New MP4 for timing review')
    args = parser.parse_args()
    if args.out.exists():
        parser.error('Choose a new output file.')
    export(args.folder,args.out,args.version)
