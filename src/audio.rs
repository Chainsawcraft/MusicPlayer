use std::{fs::File, io::BufReader, path::Path, time::Duration};

use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};

pub struct AudioEngine {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    sink: Option<Sink>,
    current_duration: Option<Duration>,
}

impl AudioEngine {
    pub fn new() -> Result<Self, String> {
        let (stream, handle) = OutputStream::try_default()
            .map_err(|err| format!("No se pudo inicializar la salida de audio: {err}"))?;

        Ok(Self {
            _stream: stream,
            handle,
            sink: None,
            current_duration: None,
        })
    }
    pub fn seek(&mut self, position: Duration) -> Result<(), String> {
        if let Some(sink) = &self.sink {
            sink.try_seek(position)
                .map_err(|err| format!("No se pudo buscar en la pista: {err}"))?;
        }
        Ok(())
    }
    pub fn play_file(&mut self, path: &Path) -> Result<Option<Duration>, String> {
        let file = File::open(path)
            .map_err(|err| format!("No se pudo abrir '{}': {err}", path.display()))?;
        let reader = BufReader::new(file);
        let source = Decoder::new(reader)
            .map_err(|err| format!("Formato no soportado o archivo dañado: {err}"))?;

        let total = source.total_duration();

        if let Some(old_sink) = self.sink.take() {
            old_sink.stop();
        }

        let sink = Sink::try_new(&self.handle)
            .map_err(|err| format!("No se pudo crear el reproductor: {err}"))?;
        sink.append(source);
        sink.play();

        self.current_duration = total;
        self.sink = Some(sink);
        Ok(total)
    }

    pub fn toggle_pause(&self) -> bool {
        let Some(sink) = &self.sink else {
            return false;
        };

        if sink.is_paused() {
            sink.play();
            false
        } else {
            sink.pause();
            true
        }
    }

    pub fn has_active_sink(&self) -> bool {
        self.sink.is_some()
    }

    pub fn elapsed(&self) -> Duration {
        self.sink
            .as_ref()
            .map(|s| s.get_pos())
            .unwrap_or(Duration::ZERO)
    }

    pub fn duration(&self) -> Option<Duration> {
        self.current_duration
    }

    pub fn is_finished(&self) -> bool {
        self.sink.as_ref().map(|s| s.empty()).unwrap_or(false)
    }
}