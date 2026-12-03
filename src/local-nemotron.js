const HEAD_SAMPLES = 4000; // 250 ms at 16 kHz
const TAIL_SAMPLES = 5600; // 350 ms at 16 kHz
const BATCH_SAMPLES = 2048; // four Silero v5 frames

function join(frames, length = frames.reduce((sum, frame) => sum + frame.length, 0)) {
  const audio = new Float32Array(length);
  let offset = 0;
  for (const frame of frames) {
    const part = frame.subarray(0, length - offset);
    audio.set(part, offset);
    offset += part.length;
    if (offset === length) break;
  }
  return audio;
}

export class LocalNemotron {
  constructor(invoke, encode) {
    this.invoke = invoke;
    this.encode = encode;
    this.queue = Promise.resolve();
    this.recent = [];
    this.turn = null;
  }

  request(action, audio, turn) {
    const task = this.queue.then(async () => {
      if (turn?.error) throw turn.error;
      try {
        return await this.invoke("local_nemotron", {
          action, wav: audio?.length ? this.encode(audio) : null,
        });
      } catch (error) {
        if (turn) turn.error = error instanceof Error ? error : new Error(String(error));
        throw error;
      }
    });
    this.queue = task.catch(() => {});
    return task;
  }

  warmup() { return this.request("warmup"); }

  frame(frame, speech) {
    this.recent.push(frame);
    // Keep enough history for the head and the frame that triggers SpeechStart.
    const maxFrames = Math.ceil(HEAD_SAMPLES / frame.length) + 1;
    if (this.recent.length > maxFrames) this.recent.shift();
    if (!this.turn) return;
    this.turn.pending.push(frame);
    if (speech) {
      this.turn.confirmed.push(...this.turn.pending);
      this.turn.pending = [];
      this.flush();
    }
  }

  start() {
    const buffered = join(this.recent);
    const frameSize = this.recent.at(-1)?.length ?? 0;
    const headAndFrame = new Float32Array(HEAD_SAMPLES + frameSize);
    const available = buffered.subarray(-headAndFrame.length);
    headAndFrame.set(available, headAndFrame.length - available.length);
    this.turn = { confirmed: [headAndFrame], pending: [], error: null };
    this.request("start", null, this.turn);
    this.flush();
  }

  flush() {
    const turn = this.turn;
    if (turn.confirmed.reduce((sum, frame) => sum + frame.length, 0) < BATCH_SAMPLES) return;
    this.request("audio", join(turn.confirmed), turn);
    turn.confirmed = [];
  }

  finish() {
    const turn = this.turn;
    this.turn = null;
    if (!turn) return Promise.reject(new Error("Local Nemotron missed the speech start"));
    // Retain only the first 350 ms of trailing audio. Interior pauses have
    // already been included each time speech resumed.
    const audio = join([...turn.confirmed, join(turn.pending, TAIL_SAMPLES)]);
    return this.request("finish", audio, turn);
  }

  cancel() {
    this.recent = [];
    if (this.turn) this.request("cancel");
    this.turn = null;
  }
}
