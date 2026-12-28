pub enum SoundControl {
    Stop,
    SetVolume(f32),
}

/// Plays `bytes` on `output`, or on the default one. The second channel hears once the
/// sound is playing, and closes if it never will.
pub fn to_speaker<B>(
    bytes: B,
    looping: bool,
    volume: f32,
    lead_in: std::time::Duration,
    output: Option<String>,
) -> (
    std::sync::mpsc::Sender<SoundControl>,
    std::sync::mpsc::Receiver<()>,
)
where
    B: AsRef<[u8]> + Send + Sync + 'static,
{
    use anlg_audio_utils::{open_default_playback_sink, open_named_playback_sink};
    use rodio::source::Source;
    use rodio::{Decoder, Player};
    let (tx, rx) = std::sync::mpsc::channel();
    let (started_tx, started_rx) = std::sync::mpsc::channel();

    std::thread::spawn(move || {
        let stream = match output.as_deref() {
            Some(name) => open_named_playback_sink(name),
            None => open_default_playback_sink(),
        };
        let Ok(stream) = stream else {
            return;
        };

        let file = std::io::Cursor::new(bytes);
        let Ok(source) = Decoder::try_from(file) else {
            return;
        };
        let source = source.skip_duration(lead_in);

        let player = Player::connect_new(stream.mixer());
        player.set_volume(volume);

        if looping {
            player.append(source.repeat_infinite());
        } else {
            player.append(source);
        }
        let _ = started_tx.send(());

        loop {
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(SoundControl::Stop) => {
                    player.stop();
                    break;
                }
                Ok(SoundControl::SetVolume(volume)) => {
                    player.set_volume(volume);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !looping && player.empty() {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    break;
                }
            }
        }
        drop(stream);
    });

    (tx, started_rx)
}
