/// The shell's colour policy. Terminal capabilities are resolved by the host;
/// application state carries only the effective choice, never environment I/O.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Theme {
    #[default]
    Mocha,
    Terminal,
    Monochrome,
}
