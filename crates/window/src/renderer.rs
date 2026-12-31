//! Which renderer draws in a 3D window, by the names that people write in `TANDA_RENDERER`. Whoever asks for one gets that one or an
//! error, and never another one in silence.
use crate::Error;

/// What draws in a 3D window
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Renderer {
    /// OpenGL 1.1, on Windows and Linux
    #[default]
    OpenGl,
    /// DirectX 12 on the graphics card that Windows lists first. Experimental
    DirectX12,
    /// DirectX 12 on the card in software that is a part of Windows, for tests and to look for mistakes. Experimental
    DirectX12Software,
}

impl Renderer {
    /// The variable of the environment in which people say which one they want
    pub const VARIABLE: &'static str = "TANDA_RENDERER";

    /// The renderer with this name, when this system has it. No name at all is OpenGL.
    pub fn named(name: &str) -> Result<Renderer, Error> {
        let renderer = match name {
            "" | "gl" => Renderer::OpenGl,
            "dx12" => Renderer::DirectX12,
            "dx12-software" => Renderer::DirectX12Software,
            _ => {
                let possible = if cfg!(windows) { "gl, dx12 or dx12-software" } else { "gl" };
                return Err(Error::NoScreen(format!("{} can be {possible} here, and not {name:?}", Renderer::VARIABLE)));
            }
        };
        renderer.here()?;
        Ok(renderer)
    }

    /// An error where this system does not have it
    pub(crate) fn here(self) -> Result<(), Error> {
        if self == Renderer::OpenGl || cfg!(windows) {
            return Ok(());
        }
        Err(Error::NoScreen(format!("DirectX 12 is only on Windows: leave {} out, or set it to gl", Renderer::VARIABLE)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renderer_has_a_name_and_nothing_else_is_guessed() {
        assert_eq!(Renderer::named(""), Ok(Renderer::OpenGl));
        assert_eq!(Renderer::named("gl"), Ok(Renderer::OpenGl));
        for wrong in ["DX12", "dx11", "vulkan", " gl", "dx12 "] {
            let Err(Error::NoScreen(text)) = Renderer::named(wrong) else { panic!("{wrong} is accepted") };
            assert!(text.contains("TANDA_RENDERER can be gl") && text.contains(&format!("{wrong:?}")), "{text}");
        }
        for (name, renderer) in [("dx12", Renderer::DirectX12), ("dx12-software", Renderer::DirectX12Software)] {
            if cfg!(windows) {
                assert_eq!(Renderer::named(name), Ok(renderer));
            } else {
                let Err(Error::NoScreen(text)) = Renderer::named(name) else { panic!("{name} is accepted") };
                assert!(text.contains("only on Windows"), "{text}");
                assert!(crate::GlWindow::open_with("none", 64, 64, renderer).is_err());
            }
        }
    }
}
