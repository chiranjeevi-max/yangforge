/**
 * Short synthesized foley. The AudioContext is created on the first unmuted
 * gesture, never on load; every voice is an oscillator through a low-pass
 * filter with a four-stage envelope. Mute is persisted by the shell.
 */

type Wave = OscillatorType;

export class Foley {
  private context: AudioContext | null = null;
  private muted: boolean;
  private failed = false;

  constructor(muted: boolean) {
    this.muted = muted;
  }

  setMuted(muted: boolean): void {
    this.muted = muted;
    if (muted) {
      void this.context?.close().catch(() => {
        // A closed context is the intended state for mute.
      });
      this.context = null;
    }
  }

  click(): void {
    this.voice(1_760, 1_180, 0.035, 0.022, "square", 2_600);
  }

  confirm(): void {
    this.voice(660, 660, 0.055, 0.026, "triangle", 2_200);
    this.voice(990, 990, 0.07, 0.022, "triangle", 2_600, 0.06);
  }

  error(): void {
    this.voice(232, 156, 0.17, 0.036, "sawtooth", 1_200);
  }

  private ensure(): AudioContext | null {
    if (this.muted || this.failed) {
      return null;
    }
    if (this.context !== null) {
      if (this.context.state === "suspended") {
        void this.context.resume().catch(() => {
          // The next gesture retries; silence is the safe fallback.
        });
      }
      return this.context;
    }
    try {
      this.context = new AudioContext({ latencyHint: "interactive" });
    } catch {
      this.failed = true;
      return null;
    }
    return this.context;
  }

  private voice(
    startHz: number,
    endHz: number,
    duration: number,
    peak: number,
    wave: Wave,
    cutoff: number,
    delay = 0,
  ): void {
    const context = this.ensure();
    if (context === null) {
      return;
    }
    const now = context.currentTime + delay;
    const attack = 0.004;
    const decay = 0.02;
    const sustain = peak * 0.42;
    const releaseAt = now + Math.max(attack + decay, duration);
    const stopAt = releaseAt + 0.06;

    const oscillator = context.createOscillator();
    oscillator.type = wave;
    oscillator.frequency.setValueAtTime(startHz, now);
    oscillator.frequency.exponentialRampToValueAtTime(Math.max(20, endHz), releaseAt);

    const filter = context.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(cutoff, now);
    filter.Q.setValueAtTime(0.7, now);

    const gain = context.createGain();
    gain.gain.setValueAtTime(0.0001, now);
    gain.gain.linearRampToValueAtTime(peak, now + attack);
    gain.gain.linearRampToValueAtTime(sustain, now + attack + decay);
    gain.gain.setValueAtTime(sustain, releaseAt);
    gain.gain.exponentialRampToValueAtTime(0.0001, stopAt);

    oscillator.connect(filter);
    filter.connect(gain);
    gain.connect(context.destination);
    oscillator.start(now);
    oscillator.stop(stopAt);
    oscillator.addEventListener("ended", () => {
      oscillator.disconnect();
      filter.disconnect();
      gain.disconnect();
    });
  }
}
