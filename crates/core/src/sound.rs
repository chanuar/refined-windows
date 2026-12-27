#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundCommand {
    ToggleMute,
    UseOutput(String),
}
