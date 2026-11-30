//! MathML, as Typst's HTML export writes it, to LaTeX for Markdown.

use typst_html::{HtmlElement, HtmlNode};

use crate::to_markdown::{attribute, elements, tag_name, text_content};

/// The LaTeX for a `<math>` element, without delimiters.
pub fn convert(math: &HtmlElement) -> String {
    row(&elements_or_text(math))
}

enum Part<'a> {
    Element(&'a HtmlElement),
    Text(&'a str),
}

fn elements_or_text(element: &HtmlElement) -> Vec<Part<'_>> {
    element
        .children
        .iter()
        .filter_map(|node| match node {
            HtmlNode::Element(child) => Some(Part::Element(child)),
            HtmlNode::Text(text, _) if !text.trim().is_empty() => Some(Part::Text(text)),
            _ => None,
        })
        .collect()
}

fn row(parts: &[Part]) -> String {
    let mut out = String::new();
    for part in parts {
        let next = match part {
            Part::Element(element) => node(element),
            Part::Text(text) => symbols(text),
        };
        push(&mut out, &next);
    }
    out
}

/// Append, keeping a command such as `\alpha` apart from a following letter.
fn push(out: &mut String, next: &str) {
    if next.starts_with(|c: char| c.is_ascii_alphabetic()) && ends_with_command(out) {
        out.push(' ');
    }
    out.push_str(next);
}

fn ends_with_command(latex: &str) -> bool {
    let rest = latex.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    rest.len() < latex.len() && rest.ends_with('\\')
}

fn inside(element: &HtmlElement) -> String {
    row(&elements_or_text(element))
}

fn node(element: &HtmlElement) -> String {
    let children: Vec<&HtmlElement> = elements(element).collect();
    let child = |i: usize| children.get(i).map(|c| node(c)).unwrap_or_default();
    match tag_name(element) {
        "mi" => identifier(&text_content(element)),
        "mn" => symbols(&text_content(element)),
        "mo" => operator(&text_content(element)),
        "mtext" => format!("\\text{{{}}}", escape_text(&text_content(element))),
        "mspace" => space(attribute(element, "width").unwrap_or_default()),
        // Without a line, it is one thing stacked on another.
        "mfrac" if is_stack(element) => {
            format!("\\genfrac{{}}{{}}{{0pt}}{{}}{{{}}}{{{}}}", child(0), child(1))
        }
        "mfrac" => format!("\\frac{{{}}}{{{}}}", child(0), child(1)),
        "msqrt" => format!("\\sqrt{{{}}}", inside(element)),
        "mroot" => format!("\\sqrt[{}]{{{}}}", child(1), child(0)),
        "msub" => format!("{}_{}", base(&children), group(&child(1))),
        "msup" => superscript(base(&children), &child(1)),
        "msubsup" => superscript(format!("{}_{}", base(&children), group(&child(1))), &child(2)),
        "munder" => under_or_over(&children, false),
        "mover" => under_or_over(&children, true),
        "munderover" => {
            format!("{}_{}^{}", limits(&children), group(&child(1)), group(&child(2)))
        }
        "mtable" => table(element, "matrix"),
        "mrow" => fenced(&children).unwrap_or_else(|| inside(element)),
        "mphantom" => format!("\\phantom{{{}}}", inside(element)),
        _ => inside(element),
    }
}

/// Braces, unless the script is a single character or command.
fn group(latex: &str) -> String {
    if latex.chars().count() == 1 {
        latex.to_string()
    } else {
        format!("{{{latex}}}")
    }
}

/// The base of a script, braced if a script would only reach its last part.
fn base(children: &[&HtmlElement]) -> String {
    let Some(element) = children.first() else {
        return "{}".into();
    };
    let latex = node(element);
    let single = matches!(tag_name(element), "mi" | "mn" | "mo" | "mrow") || latex.len() == 1;
    if single && !latex.is_empty() {
        latex
    } else {
        format!("{{{latex}}}")
    }
}

fn superscript(base: String, script: &str) -> String {
    // Primes are written after the letter, not as a superscript.
    if !script.is_empty() && script.chars().all(|c| c == '\'') {
        format!("{base}{script}")
    } else {
        format!("{base}^{}", group(script))
    }
}

/// A big operator or limit takes `_` and `^`; LaTeX places them.
fn is_operator(element: &HtmlElement) -> bool {
    tag_name(element) == "mo"
}

fn limits(children: &[&HtmlElement]) -> String {
    children.first().map(|c| node(c)).unwrap_or_default()
}

fn under_or_over(children: &[&HtmlElement], over: bool) -> String {
    let (Some(first), Some(second)) = (children.first(), children.get(1)) else {
        return children.iter().map(|c| node(c)).collect();
    };
    let body = node(first);
    let mark = text_content(second);
    if tag_name(second) == "mo" {
        let accent = match (over, mark.as_str()) {
            (true, "\u{302}" | "^" | "ˆ") => Some("hat"),
            (true, "\u{303}" | "~" | "˜") => Some("tilde"),
            (true, "\u{304}" | "¯" | "ˉ") => Some("bar"),
            (true, "\u{305}" | "‾") => Some("overline"),
            (true, "\u{307}" | "˙") => Some("dot"),
            (true, "\u{308}" | "¨") => Some("ddot"),
            (true, "\u{20d7}" | "→") => Some("vec"),
            (true, "\u{30c}" | "ˇ") => Some("check"),
            (true, "\u{306}" | "˘") => Some("breve"),
            (true, "\u{301}" | "´") => Some("acute"),
            (true, "\u{300}" | "`") => Some("grave"),
            (true, "⏞") => Some("overbrace"),
            (false, "⏟") => Some("underbrace"),
            (false, "_" | "\u{332}") => Some("underline"),
            _ => None,
        };
        if let Some(command) = accent {
            return format!("\\{command}{{{body}}}");
        }
    }
    let script = node(second);
    // A label on a brace, or a limit under an operator.
    if is_operator(first) || body.starts_with("\\overbrace") || body.starts_with("\\underbrace") {
        format!("{body}{}{}", if over { '^' } else { '_' }, group(&script))
    } else {
        let command = if over { "overset" } else { "underset" };
        format!("\\{command}{{{script}}}{{{body}}}")
    }
}

/// Rows separated by `\\` and cells by `&`.
fn table(element: &HtmlElement, plain: &str) -> String {
    let class = attribute(element, "class").unwrap_or_default();
    let environment = if class.split(' ').any(|c| c == "aligned") {
        "aligned"
    } else if class.split(' ').any(|c| c == "cases") {
        "cases"
    } else if class.split(' ').any(|c| c == "multiline-equation") {
        "gathered"
    } else {
        plain
    };
    let rows: Vec<String> = elements(element)
        .map(|r| {
            let cells: Vec<String> = elements(r).map(inside).collect();
            cells.join(" & ")
        })
        .collect();
    format!("\\begin{{{environment}}}{}\\end{{{environment}}}", rows.join(" \\\\ "))
}

/// A row that starts or ends with delimiters: a matrix, cases, or something
/// tall that the delimiters must stretch around.
fn fenced(children: &[&HtmlElement]) -> Option<String> {
    let fence = |e: &HtmlElement| {
        let text = text_content(e);
        (tag_name(e) == "mo" && "()[]{}|‖⟨⟩⌊⌋⌈⌉".contains(text.as_str()) && !text.is_empty())
            .then_some(text)
    };
    let open = children.first().and_then(|c| fence(c));
    let close = if children.len() > 1 { children.last().and_then(|c| fence(c)) } else { None };
    let start = usize::from(open.is_some());
    let end = children.len() - usize::from(close.is_some());
    let body = children.get(start..end)?;

    if let [only] = body {
        if tag_name(only) == "mtable" {
            let is_cases = attribute(only, "class").is_some_and(|c| c.contains("cases"));
            if open.as_deref() == Some("{") && close.is_none() && is_cases {
                return Some(table(only, "cases"));
            }
            let environment = match (open.as_deref(), close.as_deref()) {
                (Some("("), Some(")")) => Some("pmatrix"),
                (Some("["), Some("]")) => Some("bmatrix"),
                (Some("{"), Some("}")) => Some("Bmatrix"),
                (Some("|"), Some("|")) => Some("vmatrix"),
                (Some("‖"), Some("‖")) => Some("Vmatrix"),
                _ => None,
            };
            if let Some(environment) = environment {
                return Some(table(only, environment));
            }
        }
    }

    let (open, close) = (open?, close?);
    if let [only] = body {
        if open == "(" && close == ")" && is_stack(only) {
            let parts: Vec<String> = elements(only).map(node).collect();
            if let [top, bottom] = &parts[..] {
                return Some(format!("\\binom{{{top}}}{{{bottom}}}"));
            }
        }
    }
    if !body.iter().any(|c| is_tall(c)) {
        return None;
    }
    let content: String = body.iter().fold(String::new(), |mut out, c| {
        push(&mut out, &node(c));
        out
    });
    let mut out = format!("\\left{}", operator(&open));
    push(&mut out, &content);
    out.push_str("\\right");
    out.push_str(&operator(&close));
    Some(out)
}

fn is_stack(element: &HtmlElement) -> bool {
    tag_name(element) == "mfrac" && attribute(element, "linethickness") == Some("0")
}

fn is_tall(element: &HtmlElement) -> bool {
    matches!(tag_name(element), "mfrac" | "mtable" | "munderover")
        || elements(element).any(is_tall)
}

fn space(width: &str) -> String {
    let em: f64 = width.trim_end_matches("em").parse().unwrap_or(0.0);
    match em {
        w if w >= 1.9 => "\\qquad ",
        w if w >= 0.9 => "\\quad ",
        w if w >= 0.27 => "\\; ",
        w if w >= 0.21 => "\\: ",
        w if w > 0.0 => "\\, ",
        _ => "",
    }
    .to_string()
}

fn escape_text(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '{' | '}' | '$' | '%' | '#' | '&' | '_' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

const FUNCTIONS: &[&str] = &[
    "arccos", "arcsin", "arctan", "arg", "cos", "cosh", "cot", "coth", "csc", "deg", "det", "dim",
    "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log", "max", "min",
    "Pr", "sec", "sin", "sinh", "sup", "tan", "tanh",
];

fn word(text: &str) -> Option<String> {
    (text.chars().count() > 1 && text.chars().all(|c| c.is_alphabetic() || c == ' ')).then(|| {
        if FUNCTIONS.contains(&text) {
            format!("\\{text}")
        } else {
            format!("\\operatorname{{{}}}", text.replace(' ', "\\ "))
        }
    })
}

fn identifier(text: &str) -> String {
    if let Some(name) = word(text) {
        return name;
    }
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        // Typst writes slanted letters as their own characters, so a plain
        // letter was meant to be upright.
        (Some(c), None) if c.is_ascii_alphabetic() => format!("\\mathrm{{{c}}}"),
        _ => symbols(text),
    }
}

fn operator(text: &str) -> String {
    word(text).unwrap_or_else(|| symbols(text))
}

/// Characters to LaTeX, one by one. Unknown ones stay as they are, which
/// MathJax and KaTeX mostly understand.
fn symbols(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        // Invisible operators that guide MathML spacing.
        // Variation selectors choose between two styles of script letters.
        if ('\u{2061}'..='\u{2064}').contains(&c) || matches!(c, '\u{fe00}' | '\u{fe01}') {
            continue;
        }
        let next = match styled_letter(c) {
            Some((None, letter)) => symbol(letter),
            Some((Some(style), letter)) => format!("\\{style}{{{}}}", symbol(letter)),
            None => symbol(c),
        };
        push(&mut out, &next);
    }
    out
}

/// A letter or digit from Unicode's mathematical alphabets, as the plain
/// character and the LaTeX command for its style. Slanted is the default.
fn styled_letter(c: char) -> Option<(Option<&'static str>, char)> {
    let letterlike = |style, plain| Some((Some(style), plain));
    match c {
        'ℎ' => return Some((None, 'h')),
        'ℂ' => return letterlike("mathbb", 'C'),
        'ℍ' => return letterlike("mathbb", 'H'),
        'ℕ' => return letterlike("mathbb", 'N'),
        'ℙ' => return letterlike("mathbb", 'P'),
        'ℚ' => return letterlike("mathbb", 'Q'),
        'ℝ' => return letterlike("mathbb", 'R'),
        'ℤ' => return letterlike("mathbb", 'Z'),
        'ℬ' => return letterlike("mathcal", 'B'),
        'ℰ' => return letterlike("mathcal", 'E'),
        'ℱ' => return letterlike("mathcal", 'F'),
        'ℋ' => return letterlike("mathcal", 'H'),
        'ℐ' => return letterlike("mathcal", 'I'),
        'ℒ' => return letterlike("mathcal", 'L'),
        'ℳ' => return letterlike("mathcal", 'M'),
        'ℛ' => return letterlike("mathcal", 'R'),
        _ => {}
    }
    let code = c as u32;
    let latin = |index: u32| {
        let base = if index < 26 { b'A' as u32 + index } else { b'a' as u32 + index - 26 };
        char::from_u32(base).unwrap_or(c)
    };
    // Runs of 52 Latin letters.
    for (start, style) in [
        (0x1D400, Some("mathbf")),
        (0x1D434, None),
        (0x1D468, Some("boldsymbol")),
        (0x1D49C, Some("mathcal")),
        (0x1D4D0, Some("mathcal")),
        (0x1D504, Some("mathfrak")),
        (0x1D538, Some("mathbb")),
        (0x1D5A0, Some("mathsf")),
        (0x1D670, Some("mathtt")),
    ] {
        if (start..start + 52).contains(&code) {
            return Some((style, latin(code - start)));
        }
    }
    // Runs of Greek: 25 capitals, nabla, 25 small letters, then variants.
    const GREEK: &str = "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡϴΣΤΥΦΧΨΩ∇αβγδεζηθικλμνξοπρςστυφχψω∂ϵϑϰϕϱϖ";
    for (start, style) in [(0x1D6A8, Some("boldsymbol")), (0x1D6E2, None), (0x1D71C, Some("boldsymbol"))]
    {
        if (start..start + 58).contains(&code) {
            return GREEK.chars().nth((code - start) as usize).map(|g| (style, g));
        }
    }
    if (0x1D7CE..0x1D7D8).contains(&code) {
        return char::from_u32('0' as u32 + code - 0x1D7CE).map(|d| (Some("mathbf"), d));
    }
    None
}

fn symbol(c: char) -> String {
    let command = match c {
        'α' => "alpha", 'β' => "beta", 'γ' => "gamma", 'δ' => "delta", 'ε' => "varepsilon",
        'ϵ' => "epsilon", 'ζ' => "zeta", 'η' => "eta", 'θ' => "theta", 'ϑ' => "vartheta",
        'ι' => "iota", 'κ' => "kappa", 'λ' => "lambda", 'μ' => "mu", 'ν' => "nu", 'ξ' => "xi",
        'π' => "pi", 'ϖ' => "varpi", 'ρ' => "rho", 'ϱ' => "varrho", 'σ' => "sigma",
        'ς' => "varsigma", 'τ' => "tau", 'υ' => "upsilon", 'φ' => "varphi", 'ϕ' => "phi",
        'χ' => "chi", 'ψ' => "psi", 'ω' => "omega", 'Γ' => "Gamma", 'Δ' => "Delta",
        'Θ' => "Theta", 'Λ' => "Lambda", 'Ξ' => "Xi", 'Π' => "Pi", 'Σ' => "Sigma",
        'Υ' => "Upsilon", 'Φ' => "Phi", 'Ψ' => "Psi", 'Ω' => "Omega",
        '∑' => "sum", '∏' => "prod", '∐' => "coprod", '∫' => "int", '∬' => "iint",
        '∭' => "iiint", '∮' => "oint", '⋃' => "bigcup", '⋂' => "bigcap", '⨁' => "bigoplus",
        '⨂' => "bigotimes", '⋁' => "bigvee", '⋀' => "bigwedge",
        '∞' => "infty", '∂' => "partial", '∇' => "nabla", '±' => "pm", '∓' => "mp",
        '×' => "times", '÷' => "div", '⋅' | '·' => "cdot", '∘' => "circ", '∗' => "ast",
        '⋆' => "star", '∙' => "bullet", '⊕' => "oplus", '⊗' => "otimes", '⊙' => "odot",
        '≤' => "le", '≥' => "ge", '≠' => "ne", '≈' => "approx", '≡' => "equiv", '∼' => "sim",
        '≃' => "simeq", '≅' => "cong", '∝' => "propto", '≪' => "ll", '≫' => "gg",
        '≺' => "prec", '≻' => "succ", '≔' => "coloneqq",
        '∈' => "in", '∉' => "notin", '∋' => "ni", '⊂' => "subset", '⊃' => "supset",
        '⊆' => "subseteq", '⊇' => "supseteq", '∪' => "cup", '∩' => "cap", '∖' => "setminus",
        '∅' | '⌀' => "emptyset", '∀' => "forall", '∃' => "exists", '¬' => "neg",
        '∧' => "wedge", '∨' => "vee", '⊤' => "top", '⊥' => "bot", '⊢' => "vdash",
        '⊨' => "models", '∴' => "therefore", '∵' => "because",
        '→' => "to", '←' => "leftarrow", '↔' => "leftrightarrow", '⇒' => "Rightarrow",
        '⇐' => "Leftarrow", '⇔' => "Leftrightarrow", '↦' => "mapsto", '↑' => "uparrow",
        '↓' => "downarrow", '⟶' => "longrightarrow", '⟵' => "longleftarrow",
        '⟹' => "Longrightarrow", '⟺' => "Longleftrightarrow", '⟼' => "longmapsto",
        '↪' => "hookrightarrow", '↠' => "twoheadrightarrow", '⇀' => "rightharpoonup",
        '…' => "ldots", '⋯' => "cdots", '⋮' => "vdots", '⋱' => "ddots", '∠' => "angle",
        '△' => "triangle", '∥' => "parallel", '∣' => "mid", 'ℓ' => "ell", 'ℏ' => "hbar",
        'ℜ' => "Re", 'ℑ' => "Im", 'ℵ' => "aleph", '□' => "square", '†' => "dagger",
        '⟨' => "langle", '⟩' => "rangle", '⌊' => "lfloor", '⌋' => "rfloor",
        '⌈' => "lceil", '⌉' => "rceil",
        '‖' => return "\\|".into(),
        '−' => return "-".into(),
        '′' => return "'".into(),
        '″' => return "''".into(),
        '‴' => return "'''".into(),
        '{' | '}' | '%' | '#' | '&' | '_' | '$' => return format!("\\{c}"),
        '\\' => "backslash",
        _ => return c.to_string(),
    };
    format!("\\{command}")
}
