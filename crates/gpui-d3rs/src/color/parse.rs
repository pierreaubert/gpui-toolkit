//! CSS color string parser (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`,
//! `hsl()`, `hsla()`, `"transparent"`, and CSS named colors).

use crate::color::D3Color;

pub(crate) fn parse_css_color(input: &str) -> Option<D3Color> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }

    let lower = s.to_ascii_lowercase();
    if lower == "transparent" {
        return Some(D3Color::from_rgba_f32(0.0, 0.0, 0.0, 0.0));
    }

    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return parse_rgb_fn(inner);
    }

    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return parse_hsl_fn(inner);
    }

    lookup_named_color(&lower).map(D3Color::from_hex)
}

fn parse_hex(hex: &str) -> Option<D3Color> {
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some(D3Color::rgb(r * 17, g * 17, b * 17))
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()?;
            Some(D3Color::rgba(r * 17, g * 17, b * 17, a * 17))
        }
        6 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(D3Color::from_hex(v))
        }
        8 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(D3Color::rgba(
                ((v >> 24) & 0xFF) as u8,
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            ))
        }
        _ => None,
    }
}

fn split_color_args(inner: &str) -> Vec<&str> {
    inner
        .split(|c: char| c == ',' || c == '/' || c.is_ascii_whitespace())
        .filter(|tok| !tok.is_empty())
        .collect()
}

fn parse_alpha_token(tok: &str) -> Option<f32> {
    if let Some(pct) = tok.strip_suffix('%') {
        let v = pct.parse::<f32>().ok()?;
        v.is_finite().then_some((v / 100.0).clamp(0.0, 1.0))
    } else {
        let v = tok.parse::<f32>().ok()?;
        v.is_finite().then_some(v.clamp(0.0, 1.0))
    }
}

fn parse_rgb_channel(tok: &str) -> Option<f32> {
    if let Some(pct) = tok.strip_suffix('%') {
        let v = pct.parse::<f32>().ok()?;
        v.is_finite().then_some((v / 100.0).clamp(0.0, 1.0))
    } else {
        let v = tok.parse::<f32>().ok()?;
        v.is_finite().then_some((v / 255.0).clamp(0.0, 1.0))
    }
}

fn parse_rgb_fn(inner: &str) -> Option<D3Color> {
    let parts = split_color_args(inner);
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let r = parse_rgb_channel(parts[0])?;
    let g = parse_rgb_channel(parts[1])?;
    let b = parse_rgb_channel(parts[2])?;
    let a = if parts.len() == 4 {
        parse_alpha_token(parts[3])?
    } else {
        1.0
    };
    Some(D3Color::from_rgba_f32(r, g, b, a))
}

fn parse_hue_degrees(tok: &str) -> Option<f32> {
    if let Some(v) = tok.strip_suffix("deg") {
        v.parse::<f32>().ok()
    } else if let Some(v) = tok.strip_suffix("rad") {
        v.parse::<f32>().ok().map(f32::to_degrees)
    } else if let Some(v) = tok.strip_suffix("turn") {
        v.parse::<f32>().ok().map(|t| t * 360.0)
    } else {
        tok.parse::<f32>().ok()
    }
}

fn parse_pct_or_unit(tok: &str) -> Option<f32> {
    if let Some(pct) = tok.strip_suffix('%') {
        pct.parse::<f32>().ok().map(|v| (v / 100.0).clamp(0.0, 1.0))
    } else {
        tok.parse::<f32>().ok().map(|v| v.clamp(0.0, 1.0))
    }
}

fn parse_hsl_fn(inner: &str) -> Option<D3Color> {
    let parts = split_color_args(inner);
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let h = parse_hue_degrees(parts[0])?;
    let s = parse_pct_or_unit(parts[1])?;
    let l = parse_pct_or_unit(parts[2])?;
    if !h.is_finite() || !s.is_finite() || !l.is_finite() {
        return None;
    }
    let a = if parts.len() == 4 {
        parse_alpha_token(parts[3])?
    } else {
        1.0
    };
    Some(D3Color::from_hsl(h, s, l).with_alpha(a))
}

fn lookup_named_color(name: &str) -> Option<u32> {
    let normalized = match name {
        "darkgrey" => "darkgray",
        "darkslategrey" => "darkslategray",
        "dimgrey" => "dimgray",
        "grey" => "gray",
        "lightgrey" => "lightgray",
        "lightslategrey" => "lightslategray",
        "slategrey" => "slategray",
        other => other,
    };

    match normalized {
        "aliceblue" => Some(0xf0f8ff),
        "antiquewhite" => Some(0xfaebd7),
        "aqua" | "cyan" => Some(0x00ffff),
        "aquamarine" => Some(0x7fffd4),
        "azure" => Some(0xf0ffff),
        "beige" => Some(0xf5f5dc),
        "bisque" => Some(0xffe4c4),
        "black" => Some(0x000000),
        "blanchedalmond" => Some(0xffebcd),
        "blue" => Some(0x0000ff),
        "blueviolet" => Some(0x8a2be2),
        "brown" => Some(0xa52a2a),
        "burlywood" => Some(0xdeb887),
        "cadetblue" => Some(0x5f9ea0),
        "chartreuse" => Some(0x7fff00),
        "chocolate" => Some(0xd2691e),
        "coral" => Some(0xff7f50),
        "cornflowerblue" => Some(0x6495ed),
        "cornsilk" => Some(0xfff8dc),
        "crimson" => Some(0xdc143c),
        "darkblue" => Some(0x00008b),
        "darkcyan" => Some(0x008b8b),
        "darkgoldenrod" => Some(0xb8860b),
        "darkgray" => Some(0xa9a9a9),
        "darkgreen" => Some(0x006400),
        "darkkhaki" => Some(0xbdb76b),
        "darkmagenta" => Some(0x8b008b),
        "darkolivegreen" => Some(0x556b2f),
        "darkorange" => Some(0xff8c00),
        "darkorchid" => Some(0x9932cc),
        "darkred" => Some(0x8b0000),
        "darksalmon" => Some(0xe9967a),
        "darkseagreen" => Some(0x8fbc8f),
        "darkslateblue" => Some(0x483d8b),
        "darkslategray" => Some(0x2f4f4f),
        "darkturquoise" => Some(0x00ced1),
        "darkviolet" => Some(0x9400d3),
        "deeppink" => Some(0xff1493),
        "deepskyblue" => Some(0x00bfff),
        "dimgray" => Some(0x696969),
        "dodgerblue" => Some(0x1e90ff),
        "firebrick" => Some(0xb22222),
        "floralwhite" => Some(0xfffaf0),
        "forestgreen" => Some(0x228b22),
        "fuchsia" | "magenta" => Some(0xff00ff),
        "gainsboro" => Some(0xdcdcdc),
        "ghostwhite" => Some(0xf8f8ff),
        "gold" => Some(0xffd700),
        "goldenrod" => Some(0xdaa520),
        "gray" => Some(0x808080),
        "green" => Some(0x008000),
        "greenyellow" => Some(0xadff2f),
        "honeydew" => Some(0xf0fff0),
        "hotpink" => Some(0xff69b4),
        "indianred" => Some(0xcd5c5c),
        "indigo" => Some(0x4b0082),
        "ivory" => Some(0xfffff0),
        "khaki" => Some(0xf0e68c),
        "lavender" => Some(0xe6e6fa),
        "lavenderblush" => Some(0xfff0f5),
        "lawngreen" => Some(0x7cfc00),
        "lemonchiffon" => Some(0xfffacd),
        "lightblue" => Some(0xadd8e6),
        "lightcoral" => Some(0xf08080),
        "lightcyan" => Some(0xe0ffff),
        "lightgoldenrodyellow" => Some(0xfafad2),
        "lightgray" => Some(0xd3d3d3),
        "lightgreen" => Some(0x90ee90),
        "lightpink" => Some(0xffb6c1),
        "lightsalmon" => Some(0xffa07a),
        "lightseagreen" => Some(0x20b2aa),
        "lightskyblue" => Some(0x87cefa),
        "lightslategray" => Some(0x778899),
        "lightsteelblue" => Some(0xb0c4de),
        "lightyellow" => Some(0xffffe0),
        "lime" => Some(0x00ff00),
        "limegreen" => Some(0x32cd32),
        "linen" => Some(0xfaf0e6),
        "maroon" => Some(0x800000),
        "mediumaquamarine" => Some(0x66cdaa),
        "mediumblue" => Some(0x0000cd),
        "mediumorchid" => Some(0xba55d3),
        "mediumpurple" => Some(0x9370db),
        "mediumseagreen" => Some(0x3cb371),
        "mediumslateblue" => Some(0x7b68ee),
        "mediumspringgreen" => Some(0x00fa9a),
        "mediumturquoise" => Some(0x48d1cc),
        "mediumvioletred" => Some(0xc71585),
        "midnightblue" => Some(0x191970),
        "mintcream" => Some(0xf5fffa),
        "mistyrose" => Some(0xffe4e1),
        "moccasin" => Some(0xffe4b5),
        "navajowhite" => Some(0xffdead),
        "navy" => Some(0x000080),
        "oldlace" => Some(0xfdf5e6),
        "olive" => Some(0x808000),
        "olivedrab" => Some(0x6b8e23),
        "orange" => Some(0xffa500),
        "orangered" => Some(0xff4500),
        "orchid" => Some(0xda70d6),
        "palegoldenrod" => Some(0xeee8aa),
        "palegreen" => Some(0x98fb98),
        "paleturquoise" => Some(0xafeeee),
        "palevioletred" => Some(0xdb7093),
        "papayawhip" => Some(0xffefd5),
        "peachpuff" => Some(0xffdab9),
        "peru" => Some(0xcd853f),
        "pink" => Some(0xffc0cb),
        "plum" => Some(0xdda0dd),
        "powderblue" => Some(0xb0e0e6),
        "purple" => Some(0x800080),
        "rebeccapurple" => Some(0x663399),
        "red" => Some(0xff0000),
        "rosybrown" => Some(0xbc8f8f),
        "royalblue" => Some(0x4169e1),
        "saddlebrown" => Some(0x8b4513),
        "salmon" => Some(0xfa8072),
        "sandybrown" => Some(0xf4a460),
        "seagreen" => Some(0x2e8b57),
        "seashell" => Some(0xfff5ee),
        "sienna" => Some(0xa0522d),
        "silver" => Some(0xc0c0c0),
        "skyblue" => Some(0x87ceeb),
        "slateblue" => Some(0x6a5acd),
        "slategray" => Some(0x708090),
        "snow" => Some(0xfffafa),
        "springgreen" => Some(0x00ff7f),
        "steelblue" => Some(0x4682b4),
        "tan" => Some(0xd2b48c),
        "teal" => Some(0x008080),
        "thistle" => Some(0xd8bfd8),
        "tomato" => Some(0xff6347),
        "turquoise" => Some(0x40e0d0),
        "violet" => Some(0xee82ee),
        "wheat" => Some(0xf5deb3),
        "white" => Some(0xffffff),
        "whitesmoke" => Some(0xf5f5f5),
        "yellow" => Some(0xffff00),
        "yellowgreen" => Some(0x9acd32),
        _ => None,
    }
}
