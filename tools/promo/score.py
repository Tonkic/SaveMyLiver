"""Night Shift — original 150 BPM score, synthesized at the edit's sample rate."""
import wave
from pathlib import Path

import numpy as np

RATE, BPM, BEATS = 48000, 150, 72
STEP = RATE * 60 // BPM
TAU = 2 * np.pi


def hz(note):
    return 440 * 2 ** ((note - 69) / 12)


def score(path: Path):
    rng = np.random.default_rng(712)
    mix = np.zeros((BEATS * STEP, 2))
    duck = np.ones(len(mix))
    drums = np.zeros_like(mix)

    def clock(length):
        return np.arange(round(RATE * length)) / RATE

    def put(beat, signal, pan=0, dry=False, echo=False):
        i = round(beat * STEP)
        n = min(len(signal), len(mix) - i)
        if n <= 0:
            return
        target = drums if dry else mix
        target[i:i+n] += signal[:n, None] * np.sqrt([1-pan, 1+pan])
        if echo:
            put(beat + .75, signal * .23, .57)
            put(beat + 1.5, signal * .11, -.64)

    def noise(t, high=0):
        x = rng.standard_normal(len(t))
        if high:
            x = np.diff(x, prepend=0) * .65
        return x

    def kick(b):
        t = clock(.39)
        phase = TAU * (49*t + 3.8*(1-np.exp(-t*53)))
        put(b, .99*np.tanh(1.9*np.sin(phase))*np.exp(-12*t)
            + .16*noise(t, 1)*np.exp(-560*t), dry=True)
        i = round(b*STEP)
        duck[i:i+len(t)] *= 1 - .86*np.exp(-13*t)

    def hat(b, volume, opened=False):
        t = clock(.27 if opened else .075)
        sig = noise(t, 1) + .32*np.sign(np.sin(5124*TAU*t))
        put(b, volume * sig * np.exp(-t*(20 if opened else 85)), rng.uniform(-.45, .45), True)

    def clap(b):
        t = clock(.26)
        for j in range(3):
            x = noise(t)
            band = np.convolve(x, [.5, .36, .18, -.25, -.42, -.31], 'same')
            put(b + j*.023, .21*band*np.exp(-(85 if j < 2 else 18)*t), (j-1)*.34, True)
        put(b, .3*np.sin(TAU*193*t)*np.exp(-29*t), dry=True)

    def bass(b, note, beats, slide=0):
        t = clock(beats*60/BPM)
        bend = np.clip((t-t[-1]+.12)/.12, 0, 1)**2
        p = TAU*np.cumsum(hz(note + slide*bend + 5*np.exp(-t*42)))/RATE
        body = np.tanh(2.3*np.sin(p)+.43*np.sin(2*p)+.28*np.sin(3*p))
        put(b, .53*body*np.minimum(1,(t[-1]-t)*60) * np.exp(-.86*t))

    def bell(b, note, vel, soft=False):
        t = clock(1.2)
        phase = TAU*hz(note)*(t+.00075*(1-np.exp(-t*260)))
        x = np.sin(phase + .85*np.sin(2.01*phase)*np.exp(-18*t))
        x += .49*np.sin(1.49*phase) + .18*np.sin(3.98*phase)*np.exp(-17*t)
        tone = x if soft else np.tanh(2.1*x)
        put(b, vel*tone*np.exp(-(5 if soft else 9)*t)*np.minimum(t*800, 1), -.1, echo=True)

    def voice(b, note, length):
        # Short pitched vowel chops with moving formants; no voice samples.
        t = clock(length)
        f = hz(note)
        phase = TAU*f*(t-.003*(1-np.exp(-44*t))+.0002*np.sin(36*t))
        x = np.zeros_like(t)
        for k in range(1, 11):
            amp = np.exp(-((k*f-840+370*t/length)/300)**2)
            amp += .42*np.exp(-((k*f-1760)/460)**2) + .13/k
            x += amp*np.sin(k*phase)
        put(b, .124*x*np.sin(np.pi*t/length)**.65, .13, echo=True)

    chords = [(29, 56, 60, 63, 67), (25, 56, 60, 63, 65),
              (32, 55, 60, 63, 68), (27, 55, 58, 62, 65)]
    hook = [[(0,77),(.75,72),(1.5,80),(2.5,79),(3,77),(3.5,72)],
            [(0,73),(1,68),(1.75,72),(2,73),(3,75)],
            [(0,80),(.75,84),(1.5,82),(2,80),(2.75,75),(3.5,72)],
            [(0,75),(.75,79),(1.5,77),(2.5,72),(3,70),(3.75,72)]]
    for bar in range(17):
        b = 4*bar
        idx = (bar-2) % 4 if 2 <= bar < 16 else 0
        root, *notes = chords[idx]
        t = clock(2.44)
        pad = np.minimum(t*7, 1)*np.minimum(1, (t[-1]-t)*1.15)
        for sign in [-1, 1]:
            chord = sum(np.sin(TAU*(hz(n)+sign*.68)*t) + .22*np.sin(TAU*hz(n)*2*t) for n in notes)
            put(b, chord*pad*.043, sign*.73)
        if bar in (0, 1, 10, 16):
            for off, note in [(0,77),(1.5,84),(2.25,80)]:
                bell(b+off, note, .126, True)
            if bar == 1:
                for j in range(12):
                    hat(5+j*.25, .025+j*.008)
                voice(6, 72, .27)
                voice(6.75, 77, .34)
            if bar in (10, 16):
                kick(b)
                bass(b, root, 3)
            continue
        for j, (off, note) in enumerate(hook[idx]):
            bell(b+off, note-12 if bar in (4, 5, 12, 13) else note, .198 if j == 0 else .143)
        hits = [0, 1.5, 2.75] if bar % 2 == 0 else [0, .75, 2, 3.5]
        if bar in (9, 15):
            hits = [0, 1, 1.75, 2.5]
        for j, h in enumerate(hits):
            kick(b+h)
            dur = (hits+[4])[j+1]-h
            bass(b+h, root + (12 if h == 3.5 else 0), dur*.97, 7 if h == 2.75 else 0)
        for h in (1, 3):
            clap(b+h)
        for j in range(8):
            hat(b+j*.5, .052 if j%2 == 0 else .09, j in (1,5))
        if bar % 2:
            for j in range(3):
                hat(b+3.5+j/6, .082)
        if bar in (3, 5, 7, 9, 11, 13, 15):
            for off, note, dur in [(0,72,.24),(.75,73,.16),(1.5,77,.34),(2.75,75,.29)]:
                voice(b+off, note if idx == 1 else note-2, dur)
    for b in (8, 16, 24, 40, 48, 56, 64):
        t = clock(.8)
        air = np.convolve(noise(t), np.ones(8)/5, 'same')
        put(b-2, .23*air*(t/.8)**3, -.3)
        put(b, .22*air[::-1]*np.exp(-5*t), .4, True)
    for b in (28, 32, 36, 52, 54, 56, 68):
        bell(b, 89, .112, True)
        bell(b+.25, 96, .078, True)
    bell(69.5, 84, .062, True)
    out = np.tanh(1.24*(mix*duck[:,None]+drums))
    out[-RATE:] *= np.linspace(1, 0, RATE)[:,None]
    with wave.open(str(path), 'wb') as w:
        w.setparams((2, 2, RATE, 0, 'NONE', 'NONE'))
        w.writeframes((out*17700).astype('<i2').tobytes())


if __name__ == '__main__':
    import sys
    score(Path(sys.argv[1]))
