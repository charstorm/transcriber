use base64::{engine::general_purpose::STANDARD, Engine as _};
use sherpa_onnx::{OnlineRecognizer, OnlineRecognizerConfig, OnlineStream};
use std::{io::Cursor, path::Path};

const SAMPLE_RATE: u32 = 16000;

pub(crate) struct Nemotron {
    stream: Option<OnlineStream>,
    recognizer: OnlineRecognizer,
}

impl Nemotron {
    pub(crate) fn load(model_dir: &Path) -> Result<Self, String> {
        let model_file = |name: &str| {
            let path = model_dir.join(name);
            match path.metadata() {
                Ok(metadata) if metadata.is_file() && metadata.len() > 0 => {}
                _ => return Err(format!("Missing Nemotron model file: {}", path.display())),
            }
            path.into_os_string()
                .into_string()
                .map(Some)
                .map_err(|_| "Nemotron model path must be valid UTF-8".to_string())
        };

        let mut config = OnlineRecognizerConfig {
            decoding_method: Some("greedy_search".into()),
            enable_endpoint: false, // The app's VAD ends the turn.
            ..Default::default()
        };
        let model = &mut config.model_config;
        model.provider = Some("cpu".into());
        model.num_threads = 2;
        model.tokens = model_file("tokens.txt")?;
        model.transducer.encoder = model_file("encoder.int8.onnx")?;
        model.transducer.decoder = model_file("decoder.int8.onnx")?;
        model.transducer.joiner = model_file("joiner.int8.onnx")?;

        let recognizer = OnlineRecognizer::create(&config)
            .ok_or_else(|| format!("Could not load Nemotron from {}", model_dir.display()))?;
        let warmup = recognizer.create_stream();
        warmup.accept_waveform(SAMPLE_RATE as i32, &[0.0; SAMPLE_RATE as usize]);
        warmup.input_finished();
        while recognizer.is_ready(&warmup) {
            recognizer.decode(&warmup);
        }
        Ok(Self {
            stream: None,
            recognizer,
        })
    }

    pub(crate) fn request(&mut self, action: &str, wav: Option<&str>) -> Result<String, String> {
        match action {
            "warmup" => {}
            "start" => self.stream = Some(self.recognizer.create_stream()),
            "cancel" => self.stream = None,
            "audio" | "finish" => {
                let stream = self
                    .stream
                    .as_ref()
                    .ok_or("No active Nemotron speech turn")?;
                if let Some(wav) = wav {
                    let samples = decode_wav(wav)?;
                    stream.accept_waveform(SAMPLE_RATE as i32, &samples);
                }
                if action == "finish" {
                    stream.input_finished();
                }
                while self.recognizer.is_ready(stream) {
                    self.recognizer.decode(stream);
                }
                if action == "finish" {
                    let result = self.recognizer.get_result(stream);
                    self.stream = None;
                    return result
                        .map(|result| result.text.trim().to_owned())
                        .ok_or_else(|| "Nemotron returned no result".into());
                }
            }
            _ => return Err("Unknown Nemotron command".into()),
        }
        Ok(String::new())
    }
}

fn decode_wav(encoded: &str) -> Result<Vec<f32>, String> {
    let decoded = STANDARD
        .decode(encoded)
        .map_err(|err| format!("Invalid Nemotron audio payload: {err}"))?;
    let mut wav = hound::WavReader::new(Cursor::new(decoded))
        .map_err(|err| format!("Invalid Nemotron WAV: {err}"))?;
    let spec = wav.spec();
    if spec.sample_rate != SAMPLE_RATE
        || spec.channels != 1
        || spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
    {
        return Err("Nemotron expects 16 kHz mono PCM16 audio".into());
    }
    wav.samples::<i16>()
        .map(|sample| {
            sample
                .map(|value| f32::from(value) / 32768.0)
                .map_err(|err| format!("Invalid Nemotron WAV samples: {err}"))
        })
        .collect()
}
