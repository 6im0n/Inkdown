mod mermaid;
mod render;
mod search;
mod terminal;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Rich,
    Split,
    Text,
}

fn main() {}
