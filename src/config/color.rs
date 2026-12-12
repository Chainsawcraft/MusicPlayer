use iced::Color;

/// Convierte #RRGGBB o #RRGGBBAA a un color de Iced.
/// Los valores inválidos usan el color alternativo indicado por el llamador.
pub fn parse_hex(value: &str, alpha: f32) -> Option<Color> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 && hex.len() != 8 {
        return None;
    }

    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    let embedded_alpha = if hex.len() == 8 {
        u8::from_str_radix(&hex[6..8], 16).ok()? as f32 / 255.0
    } else {
        1.0
    };

    Some(Color::from_rgba(
        red as f32 / 255.0,
        green as f32 / 255.0,
        blue as f32 / 255.0,
        alpha.clamp(0.0, 1.0) * embedded_alpha,
    ))
}

pub trait ToIcedColor {
    fn to_iced_color(&self, alpha: f32) -> Color;
}

impl ToIcedColor for String {
    fn to_iced_color(&self, alpha: f32) -> Color {
        parse_hex(self, alpha).unwrap_or(Color::from_rgba(1.0, 0.0, 1.0, alpha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rgb_and_rejects_invalid_values() {
        assert!(parse_hex("#8B83E8", 1.0).is_some());
        assert!(parse_hex("#8B83E880", 1.0).is_some());
        assert!(parse_hex("purple", 1.0).is_none());
    }
}
