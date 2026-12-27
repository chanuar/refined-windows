#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundCommand {
    ToggleMute,
    ToggleOutputs,
    UseOutput(String),
}
