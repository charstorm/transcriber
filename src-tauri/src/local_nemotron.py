"""Private stdio protocol for the transcriber desktop app."""
import base64
import io
import json
import sys
import wave


def send(**reply):
    print(json.dumps(reply), flush=True)


def main():
    try:
        sys.path.insert(0, sys.argv[1])
        import numpy as np
        from asr_models import build_nemotron

        recognizer = build_nemotron()
        warmup = recognizer.create_stream()
        warmup.accept_waveform(16000, np.zeros(16000, dtype=np.float32))
        warmup.input_finished()
        while recognizer.is_ready(warmup):
            recognizer.decode_stream(warmup)
    except Exception as exc:
        send(error=f"Could not load local Nemotron: {exc}")
        return

    send(text="")
    stream = None
    for line in sys.stdin:
        try:
            request = json.loads(line)
            action = request["action"]
            text = ""
            if action == "start":
                stream = recognizer.create_stream()
            elif action == "cancel":
                stream = None
            elif action in ("audio", "finish"):
                if stream is None:
                    raise ValueError("no active speech turn")
                if request.get("wav"):
                    with wave.open(io.BytesIO(base64.b64decode(request["wav"])), "rb") as wav:
                        if (wav.getframerate(), wav.getnchannels(), wav.getsampwidth()) != (16000, 1, 2):
                            raise ValueError("expected 16 kHz mono PCM16 audio")
                        pcm = np.frombuffer(wav.readframes(wav.getnframes()), dtype="<i2")
                    stream.accept_waveform(16000, pcm.astype(np.float32) / 32768)
                if action == "finish":
                    stream.input_finished()
                while recognizer.is_ready(stream):
                    recognizer.decode_stream(stream)
                if action == "finish":
                    result = recognizer.get_result(stream)
                    text = (getattr(result, "text", result) or "").strip()
                    stream = None
            else:
                raise ValueError("unknown worker command")
            send(text=text)
        except Exception as exc:
            stream = None
            send(error=f"Local Nemotron: {exc}")


if __name__ == "__main__":
    main()
