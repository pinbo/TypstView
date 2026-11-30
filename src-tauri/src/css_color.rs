//! The text color in an HTML `style` attribute.

/// The `color` that `style` sets, as `#rrggbb` or `#rrggbbaa`. `None` if it
/// sets none that is understood. As in CSS, the last one understood counts, and
/// `background-color` is something else.
pub fn text_color(style: &str) -> Option<String> {
    style
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .filter(|(property, _)| property.trim().eq_ignore_ascii_case("color"))
        .filter_map(|(_, value)| {
            let value = value.trim().to_ascii_lowercase();
            let value = value.split('!').next().unwrap_or_default().trim_end();
            parse(value)
        })
        .next_back()
}

fn parse(value: &str) -> Option<String> {
    if let Some(digits) = value.strip_prefix('#') {
        return hex(digits);
    }
    if let Some((function, rest)) = value.split_once('(') {
        return rgb(function.trim_end(), rest.strip_suffix(')')?);
    }
    named(value).map(|code| format!("#{code:06x}"))
}

/// Three, four, six or eight hexadecimal digits, written out in full.
fn hex(digits: &str) -> Option<String> {
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        3 | 4 => Some(format!(
            "#{}",
            digits.chars().flat_map(|c| [c, c]).collect::<String>()
        )),
        6 | 8 => Some(format!("#{digits}")),
        _ => None,
    }
}

/// The inside of `rgb(..)` or `rgba(..)`, with commas or without.
fn rgb(function: &str, arguments: &str) -> Option<String> {
    if !matches!(function, "rgb" | "rgba") {
        return None;
    }
    let parts: Vec<&str> = arguments
        .split(|c: char| c.is_ascii_whitespace() || c == ',' || c == '/')
        .filter(|p| !p.is_empty())
        .collect();
    if !matches!(parts.len(), 3 | 4) {
        return None;
    }
    let mut out = String::from("#");
    for (i, part) in parts.iter().enumerate() {
        let (number, percent) = match part.strip_suffix('%') {
            Some(number) => (number, true),
            None => (*part, false),
        };
        let number: f64 = number.parse().ok().filter(|n: &f64| n.is_finite())?;
        // The fourth is the opacity, from nothing to one.
        let full = match (percent, i) {
            (true, _) => 100.0,
            (false, 3) => 1.0,
            (false, _) => 255.0,
        };
        let byte = (number / full * 255.0).round().clamp(0.0, 255.0) as u8;
        out.push_str(&format!("{byte:02x}"));
    }
    Some(out)
}

/// CSS's named colors. Typst has some of these names, in other shades.
fn named(name: &str) -> Option<u32> {
    NAMES
        .split_ascii_whitespace()
        .find_map(|entry| {
            let (known, code) = entry.split_once(':')?;
            (known == name).then_some(code)
        })
        .and_then(|code| u32::from_str_radix(code, 16).ok())
}

const NAMES: &str = "\
aliceblue:f0f8ff antiquewhite:faebd7 aqua:00ffff aquamarine:7fffd4 azure:f0ffff \
beige:f5f5dc bisque:ffe4c4 black:000000 blanchedalmond:ffebcd blue:0000ff \
blueviolet:8a2be2 brown:a52a2a burlywood:deb887 cadetblue:5f9ea0 chartreuse:7fff00 \
chocolate:d2691e coral:ff7f50 cornflowerblue:6495ed cornsilk:fff8dc crimson:dc143c \
cyan:00ffff darkblue:00008b darkcyan:008b8b darkgoldenrod:b8860b darkgray:a9a9a9 \
darkgreen:006400 darkgrey:a9a9a9 darkkhaki:bdb76b darkmagenta:8b008b \
darkolivegreen:556b2f darkorange:ff8c00 darkorchid:9932cc darkred:8b0000 \
darksalmon:e9967a darkseagreen:8fbc8f darkslateblue:483d8b darkslategray:2f4f4f \
darkslategrey:2f4f4f darkturquoise:00ced1 darkviolet:9400d3 deeppink:ff1493 \
deepskyblue:00bfff dimgray:696969 dimgrey:696969 dodgerblue:1e90ff \
firebrick:b22222 floralwhite:fffaf0 forestgreen:228b22 fuchsia:ff00ff \
gainsboro:dcdcdc ghostwhite:f8f8ff gold:ffd700 goldenrod:daa520 gray:808080 \
green:008000 greenyellow:adff2f grey:808080 honeydew:f0fff0 hotpink:ff69b4 \
indianred:cd5c5c indigo:4b0082 ivory:fffff0 khaki:f0e68c lavender:e6e6fa \
lavenderblush:fff0f5 lawngreen:7cfc00 lemonchiffon:fffacd lightblue:add8e6 \
lightcoral:f08080 lightcyan:e0ffff lightgoldenrodyellow:fafad2 lightgray:d3d3d3 \
lightgreen:90ee90 lightgrey:d3d3d3 lightpink:ffb6c1 lightsalmon:ffa07a \
lightseagreen:20b2aa lightskyblue:87cefa lightslategray:778899 \
lightslategrey:778899 lightsteelblue:b0c4de lightyellow:ffffe0 lime:00ff00 \
limegreen:32cd32 linen:faf0e6 magenta:ff00ff maroon:800000 \
mediumaquamarine:66cdaa mediumblue:0000cd mediumorchid:ba55d3 \
mediumpurple:9370db mediumseagreen:3cb371 mediumslateblue:7b68ee \
mediumspringgreen:00fa9a mediumturquoise:48d1cc mediumvioletred:c71585 \
midnightblue:191970 mintcream:f5fffa mistyrose:ffe4e1 moccasin:ffe4b5 \
navajowhite:ffdead navy:000080 oldlace:fdf5e6 olive:808000 olivedrab:6b8e23 \
orange:ffa500 orangered:ff4500 orchid:da70d6 palegoldenrod:eee8aa \
palegreen:98fb98 paleturquoise:afeeee palevioletred:db7093 papayawhip:ffefd5 \
peachpuff:ffdab9 peru:cd853f pink:ffc0cb plum:dda0dd powderblue:b0e0e6 \
purple:800080 rebeccapurple:663399 red:ff0000 rosybrown:bc8f8f royalblue:4169e1 \
saddlebrown:8b4513 salmon:fa8072 sandybrown:f4a460 seagreen:2e8b57 \
seashell:fff5ee sienna:a0522d silver:c0c0c0 skyblue:87ceeb slateblue:6a5acd \
slategray:708090 slategrey:708090 snow:fffafa springgreen:00ff7f \
steelblue:4682b4 tan:d2b48c teal:008080 thistle:d8bfd8 tomato:ff6347 \
turquoise:40e0d0 violet:ee82ee wheat:f5deb3 white:ffffff whitesmoke:f5f5f5 \
yellow:ffff00 yellowgreen:9acd32";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_text_color_of_a_style() {
        for (style, color) in [
            ("color: red", "#ff0000"),
            ("COLOR:Green;", "#008000"),
            ("color:#F00", "#ff0000"),
            ("color: #0074d9", "#0074d9"),
            ("color: #11223344", "#11223344"),
            ("color: #abcd", "#aabbccdd"),
            ("color: rgb(0, 128, 255)", "#0080ff"),
            ("color: rgb(100% 0% 50% / 50%)", "#ff008080"),
            ("color: rgba(0,0,0,0.5)", "#00000080"),
            ("color: rgb(999, -5, 0)", "#ff0000"),
            ("font-weight: bold; color: navy !important", "#000080"),
            ("color: red; color: blue", "#0000ff"),
            ("color: blue; color: nonsense", "#0000ff"),
            ("background-color: yellow; color: black", "#000000"),
        ] {
            assert_eq!(text_color(style).as_deref(), Some(color), "{style}");
        }
        for style in [
            "",
            "red",
            "background-color: red",
            "color: nonsense",
            "color: #12",
            "color: #ggg",
            "color: rgb(1, 2)",
            "color: rgb(a, b, c)",
            "color: rgb(NaN, 0, 0)",
            "color: hsl(0, 100%, 50%)",
            "color: var(--x)",
            "color: red\") #panic(\"",
        ] {
            assert_eq!(text_color(style), None, "{style}");
        }
        assert_eq!(NAMES.split_ascii_whitespace().count(), 148);
        assert!(NAMES
            .split_ascii_whitespace()
            .all(|e| e.split_once(':').is_some_and(|(_, code)| hex(code).is_some() && code.len() == 6)));
    }
}
