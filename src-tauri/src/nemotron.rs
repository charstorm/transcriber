use base64::{engine::general_purpose::STANDARD, Engine as _};
use sherpa_onnx::{OnlineRecognizer, OnlineRecognizerConfig, OnlineStream};
use std::{collections::BTreeSet, fs, io::Cursor, path::Path};

const SAMPLE_RATE: u32 = 16000;

pub(crate) struct Nemotron {
    stream: Option<OnlineStream>,
    recognizer: OnlineRecognizer,
}

impl Nemotron {
    pub(crate) fn load(model_dir: &Path, cache_dir: &Path) -> Result<Self, String> {
        let model_file = |name: &str| {
            let path = model_dir.join(name);
            match path.metadata() {
                Ok(metadata) if metadata.is_file() && metadata.len() > 0 => {}
                _ => return Err(format!("Missing Nemotron model file: {}", path.display())),
            }
            path.into_os_string()
                .into_string()
                .map_err(|_| "Nemotron model path must be valid UTF-8".to_string())
        };

        let mut config = OnlineRecognizerConfig {
            decoding_method: Some("modified_beam_search".into()),
            max_active_paths: 4,
            hotwords_score: 2.0,
            enable_endpoint: false, // The app's VAD ends the turn.
            ..Default::default()
        };
        let model = &mut config.model_config;
        model.provider = Some("cpu".into());
        model.num_threads = 2;
        let tokens = model_file("tokens.txt")?;
        model.bpe_vocab = Some(prepare_bpe_vocab(Path::new(&tokens), cache_dir)?);
        model.tokens = Some(tokens);
        model.modeling_unit = Some("bpe".into());
        model.transducer.encoder = Some(model_file("encoder.int8.onnx")?);
        model.transducer.decoder = Some(model_file("decoder.int8.onnx")?);
        model.transducer.joiner = Some(model_file("joiner.int8.onnx")?);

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

    pub(crate) fn request(
        &mut self,
        action: &str,
        wav: Option<&str>,
        phrases: &[String],
    ) -> Result<String, String> {
        match action {
            "warmup" => {}
            "start" => {
                let hotwords = command_hotwords(phrases);
                self.stream = Some(if hotwords.is_empty() {
                    self.recognizer.create_stream()
                } else {
                    self.recognizer.create_stream_with_hotwords(&hotwords)
                });
            }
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

fn prepare_bpe_vocab(tokens_path: &Path, cache_dir: &Path) -> Result<String, String> {
    // The Nemotron bundle ships tokens.txt without a BPE vocabulary.
    // Preserve the tokenizer's piece order as the BPE merge priority.
    let tokens = fs::read_to_string(tokens_path)
        .map_err(|err| format!("Could not read Nemotron tokens: {err}"))?;
    let mut vocab = String::new();
    for line in tokens.lines() {
        let mut fields = line.split_whitespace();
        if let (Some(piece), Some(id)) = (fields.next(), fields.next()) {
            let id = id
                .parse::<i32>()
                .map_err(|err| format!("Invalid Nemotron token ID: {err}"))?;
            vocab.push_str(piece);
            vocab.push('\t');
            vocab.push_str(&(-i64::from(id)).to_string());
            vocab.push('\n');
        }
    }
    fs::create_dir_all(cache_dir)
        .map_err(|err| format!("Could not create the Nemotron vocabulary cache: {err}"))?;
    let path = cache_dir.join("nemotron-bpe.vocab");
    fs::write(&path, vocab).map_err(|err| format!("Could not write Nemotron vocabulary: {err}"))?;
    path.into_os_string()
        .into_string()
        .map_err(|_| "Nemotron vocabulary path must be valid UTF-8".to_string())
}

fn command_hotwords(phrases: &[String]) -> String {
    let mut hotwords = BTreeSet::new();
    for phrase in phrases {
        // Match the command parser's word boundaries and avoid sherpa-onnx's
        // syntax for separating phrases and specifying boost scores.
        let words = phrase
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if words.is_empty() {
            continue;
        }
        let lowercase = words.to_ascii_lowercase();
        let mut sentence_case = lowercase.clone();
        sentence_case[..1].make_ascii_uppercase();
        hotwords.extend([words, lowercase, sentence_case]);
    }
    hotwords.into_iter().collect::<Vec<_>>().join("/")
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
