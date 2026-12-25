//! Equation conversion between the EqEdit script language and Office MathML.

use super::read::xml::Element;
use super::write::escape;
use rhwp::doclang::eqedit::latex::command_for;
use rhwp::doclang::eqedit::lexer::lex;
use rhwp::doclang::eqedit::parser::{parse, Node};

/// LaTeX command name, Unicode symbol, EqEdit word that produces it.
const SYMBOLS: &[(&str, &str, &str)] = &[
    ("alpha", "α", "alpha"),
    ("beta", "β", "beta"),
    ("gamma", "γ", "gamma"),
    ("delta", "δ", "delta"),
    ("epsilon", "ϵ", "epsilon"),
    ("varepsilon", "ε", "varepsilon"),
    ("zeta", "ζ", "zeta"),
    ("eta", "η", "eta"),
    ("theta", "θ", "theta"),
    ("vartheta", "ϑ", "vartheta"),
    ("iota", "ι", "iota"),
    ("kappa", "κ", "kappa"),
    ("lambda", "λ", "lambda"),
    ("mu", "μ", "mu"),
    ("nu", "ν", "nu"),
    ("xi", "ξ", "xi"),
    ("omicron", "ο", "omicron"),
    ("pi", "π", "pi"),
    ("varpi", "ϖ", "varpi"),
    ("rho", "ρ", "rho"),
    ("varrho", "ϱ", "varrho"),
    ("sigma", "σ", "sigma"),
    ("varsigma", "ς", "varsigma"),
    ("tau", "τ", "tau"),
    ("upsilon", "υ", "upsilon"),
    ("phi", "ϕ", "phi"),
    ("varphi", "φ", "varphi"),
    ("chi", "χ", "chi"),
    ("psi", "ψ", "psi"),
    ("omega", "ω", "omega"),
    ("Gamma", "Γ", "GAMMA"),
    ("Delta", "Δ", "DELTA"),
    ("Theta", "Θ", "THETA"),
    ("Lambda", "Λ", "LAMBDA"),
    ("Xi", "Ξ", "XI"),
    ("Pi", "Π", "PI"),
    ("Sigma", "Σ", "SIGMA"),
    ("Upsilon", "Υ", "UPSILON"),
    ("Phi", "Φ", "PHI"),
    ("Psi", "Ψ", "PSI"),
    ("Omega", "Ω", "OMEGA"),
    ("Alpha", "Α", "ALPHA"),
    ("Beta", "Β", "BETA"),
    ("sum", "∑", "sum"),
    ("prod", "∏", "prod"),
    ("int", "∫", "int"),
    ("oint", "∮", "oint"),
    ("iint", "∬", "iint"),
    ("iiint", "∭", "iiint"),
    ("coprod", "∐", "coprod"),
    ("bigcup", "⋃", "bigcup"),
    ("bigcap", "⋂", "bigcap"),
    ("times", "×", "times"),
    ("div", "÷", "div"),
    ("cdot", "⋅", "cdot"),
    ("pm", "±", "pm"),
    ("mp", "∓", "mp"),
    ("ast", "∗", "ast"),
    ("star", "⋆", "star"),
    ("circ", "∘", "circ"),
    ("bullet", "∙", "bullet"),
    ("oplus", "⊕", "oplus"),
    ("otimes", "⊗", "otimes"),
    ("leq", "≤", "leq"),
    ("geq", "≥", "geq"),
    ("neq", "≠", "neq"),
    ("approx", "≈", "approx"),
    ("equiv", "≡", "equiv"),
    ("cong", "≅", "cong"),
    ("sim", "∼", "sim"),
    ("simeq", "≃", "simeq"),
    ("propto", "∝", "propto"),
    ("ll", "≪", "ll"),
    ("gg", "≫", "gg"),
    ("rightarrow", "→", "rarrow"),
    ("leftarrow", "←", "larrow"),
    ("leftrightarrow", "↔", "lrarrow"),
    ("Rightarrow", "⇒", "Rarrow"),
    ("Leftarrow", "⇐", "Larrow"),
    ("uparrow", "↑", "uparrow"),
    ("downarrow", "↓", "downarrow"),
    ("mapsto", "↦", "mapsto"),
    ("infty", "∞", "inf"),
    ("in", "∈", "in"),
    ("notin", "∉", "notin"),
    ("ni", "∋", "ni"),
    ("subset", "⊂", "subset"),
    ("supset", "⊃", "supset"),
    ("subseteq", "⊆", "subseteq"),
    ("supseteq", "⊇", "supseteq"),
    ("cup", "∪", "cup"),
    ("cap", "∩", "cap"),
    ("emptyset", "∅", "emptyset"),
    ("forall", "∀", "forall"),
    ("exists", "∃", "exist"),
    ("nabla", "∇", "nabla"),
    ("partial", "∂", "partial"),
    ("therefore", "∴", "therefore"),
    ("because", "∵", "because"),
    ("neg", "¬", "neg"),
    ("wedge", "∧", "wedge"),
    ("vee", "∨", "vee"),
    ("cdots", "⋯", "cdots"),
    ("ldots", "…", "ldots"),
    ("vdots", "⋮", "vdots"),
    ("ddots", "⋱", "ddots"),
    ("langle", "⟨", "langle"),
    ("rangle", "⟩", "rangle"),
    ("lfloor", "⌊", "lfloor"),
    ("rfloor", "⌋", "rfloor"),
    ("lceil", "⌈", "lceil"),
    ("rceil", "⌉", "rceil"),
    ("perp", "⊥", "perp"),
    ("parallel", "∥", "parallel"),
    ("mid", "∣", "mid"),
    ("vdash", "⊢", "vdash"),
    ("models", "⊨", "models"),
    ("asymp", "≍", "asymp"),
    ("doteq", "≐", "doteq"),
    ("prec", "≺", "prec"),
    ("succ", "≻", "succ"),
    ("preceq", "⪯", "preceq"),
    ("succeq", "⪰", "succeq"),
    ("top", "⊤", "top"),
    ("bot", "⊥", "bot"),
    ("setminus", "∖", "setminus"),
    ("triangle", "△", "triangle"),
    ("diamond", "⋄", "diamond"),
    ("surd", "√", "surd"),
    ("wp", "℘", "wp"),
    ("sharp", "♯", "sharp"),
    ("flat", "♭", "flat"),
    ("natural", "♮", "natural"),
    ("longrightarrow", "⟶", "longrightarrow"),
    ("longleftarrow", "⟵", "longleftarrow"),
    ("Longrightarrow", "⟹", "Longrightarrow"),
    ("Longleftarrow", "⟸", "Longleftarrow"),
    ("hookrightarrow", "↪", "hookrightarrow"),
    ("hookleftarrow", "↩", "hookleftarrow"),
    ("nearrow", "↗", "nearrow"),
    ("searrow", "↘", "searrow"),
    ("swarrow", "↙", "swarrow"),
    ("nwarrow", "↖", "nwarrow"),
    ("prime", "′", "prime"),
    ("angle", "∠", "angle"),
    ("Re", "ℜ", "Re"),
    ("Im", "ℑ", "Im"),
    ("aleph", "ℵ", "aleph"),
];

/// Accent command, combining character, EqEdit word.
const ACCENTS: &[(&str, &str, &str)] = &[
    ("hat", "\u{302}", "hat"),
    ("widehat", "\u{302}", "widehat"),
    ("vec", "\u{20D7}", "vec"),
    ("overrightarrow", "\u{20D7}", "overrightarrow"),
    ("dot", "\u{307}", "dot"),
    ("ddot", "\u{308}", "ddot"),
    ("tilde", "\u{303}", "tilde"),
    ("widetilde", "\u{303}", "widetilde"),
    ("acute", "\u{301}", "acute"),
    ("grave", "\u{300}", "grave"),
    ("check", "\u{30C}", "check"),
    ("breve", "\u{306}", "breve"),
    ("mathring", "\u{30A}", "mathring"),
];

/// Converts an EqEdit script to the content of an `m:oMath` element.
///
/// `None` when the script cannot be parsed.
pub(crate) fn from_script(script: &str) -> Option<String> {
    let node = parse(&lex(script)).ok()?;
    let mut out = String::new();
    emit(&node, false, &mut out);
    Some(out)
}

fn run(text: &str, upright: bool, out: &mut String) {
    out.push_str("<m:r>");
    if upright {
        out.push_str("<m:rPr><m:sty m:val=\"p\"/></m:rPr>");
    }
    out.push_str("<m:t xml:space=\"preserve\">");
    out.push_str(&escape(text));
    out.push_str("</m:t></m:r>");
}

fn wrap(tag: &str, node: &Node, upright: bool, out: &mut String) {
    out.push_str(&format!("<m:{tag}>"));
    emit(node, upright, out);
    out.push_str(&format!("</m:{tag}>"));
}

fn symbol_for(word: &str) -> Option<(&'static str, &'static str)> {
    let command = command_for(word)?;
    Some(
        SYMBOLS
            .iter()
            .find(|entry| entry.0 == command)
            .map_or((command, command), |entry| (command, entry.1)),
    )
}

fn is_nary(command: &str) -> bool {
    matches!(
        command,
        "sum" | "prod" | "int" | "oint" | "iint" | "iiint" | "coprod" | "bigcup" | "bigcap"
    )
}

fn nary(
    command: &str,
    lower: Option<&Node>,
    upper: Option<&Node>,
    upright: bool,
    out: &mut String,
) {
    let chr = SYMBOLS
        .iter()
        .find(|entry| entry.0 == command)
        .map_or("∑", |entry| entry.1);
    let limits = if command.contains("int") {
        "subSup"
    } else {
        "undOvr"
    };
    out.push_str(&format!(
        "<m:nary><m:naryPr><m:chr m:val=\"{chr}\"/><m:limLoc m:val=\"{limits}\"/>"
    ));
    if lower.is_none() {
        out.push_str("<m:subHide m:val=\"1\"/>");
    }
    if upper.is_none() {
        out.push_str("<m:supHide m:val=\"1\"/>");
    }
    out.push_str("</m:naryPr><m:sub>");
    if let Some(node) = lower {
        emit(node, upright, out);
    }
    out.push_str("</m:sub><m:sup>");
    if let Some(node) = upper {
        emit(node, upright, out);
    }
    // The operand follows the operator as a sibling in the script language.
    out.push_str("</m:sup><m:e/></m:nary>");
}

fn delimiter(value: &str) -> &str {
    match value {
        "." => "",
        "\\{" => "{",
        "\\}" => "}",
        other => other,
    }
}

fn delimited(open: &str, close: &str, inner: &str, out: &mut String) {
    out.push_str(&format!(
        "<m:d><m:dPr><m:begChr m:val=\"{}\"/><m:endChr m:val=\"{}\"/></m:dPr><m:e>{inner}</m:e></m:d>",
        escape(open),
        escape(close)
    ));
}

fn emit(node: &Node, upright: bool, out: &mut String) {
    match node {
        Node::Number(text) => run(text, true, out),
        Node::Ident(text) => run(text, upright, out),
        Node::Symbol(c) => run(&c.to_string(), upright, out),
        Node::ThinSpace => run("\u{2009}", true, out),
        Node::Space => run(" ", true, out),
        Node::Group(nodes) => {
            for child in nodes {
                emit(child, upright, out);
            }
        }
        Node::Frac(a, b) | Node::Atop(a, b) => {
            out.push_str("<m:f>");
            if matches!(node, Node::Atop(..)) {
                out.push_str("<m:fPr><m:type m:val=\"noBar\"/></m:fPr>");
            }
            wrap("num", a, upright, out);
            wrap("den", b, upright, out);
            out.push_str("</m:f>");
        }
        Node::Sup(base, exp) => match base.as_ref() {
            Node::Sub(inner, sub) => {
                out.push_str("<m:sSubSup>");
                wrap("e", inner, upright, out);
                wrap("sub", sub, upright, out);
                wrap("sup", exp, upright, out);
                out.push_str("</m:sSubSup>");
            }
            _ => {
                out.push_str("<m:sSup>");
                wrap("e", base, upright, out);
                wrap("sup", exp, upright, out);
                out.push_str("</m:sSup>");
            }
        },
        Node::Sub(base, sub) => {
            out.push_str("<m:sSub>");
            wrap("e", base, upright, out);
            wrap("sub", sub, upright, out);
            out.push_str("</m:sSub>");
        }
        Node::Sqrt(arg) => {
            out.push_str("<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/>");
            wrap("e", arg, upright, out);
            out.push_str("</m:rad>");
        }
        Node::Root(index, arg) => {
            out.push_str("<m:rad>");
            wrap("deg", index, upright, out);
            wrap("e", arg, upright, out);
            out.push_str("</m:rad>");
        }
        Node::Command(word) => match symbol_for(word) {
            Some((command, _)) if is_nary(command) => nary(command, None, None, upright, out),
            Some((command, glyph)) => run(glyph, command == glyph, out),
            None => run(word, upright, out),
        },
        Node::Decoration(accent, target) => {
            if let Some(entry) = ACCENTS.iter().find(|entry| entry.0 == accent) {
                out.push_str(&format!(
                    "<m:acc><m:accPr><m:chr m:val=\"{}\"/></m:accPr>",
                    entry.1
                ));
                wrap("e", target, upright, out);
                out.push_str("</m:acc>");
            } else if accent == "overbrace" || accent == "underbrace" {
                let (chr, pos) = if accent == "overbrace" {
                    ("⏞", "top")
                } else {
                    ("⏟", "bot")
                };
                out.push_str(&format!(
                    "<m:groupChr><m:groupChrPr><m:chr m:val=\"{chr}\"/><m:pos m:val=\"{pos}\"/></m:groupChrPr>"
                ));
                wrap("e", target, upright, out);
                out.push_str("</m:groupChr>");
            } else {
                let pos = if accent == "underline" { "bot" } else { "top" };
                out.push_str(&format!(
                    "<m:bar><m:barPr><m:pos m:val=\"{pos}\"/></m:barPr>"
                ));
                wrap("e", target, upright, out);
                out.push_str("</m:bar>");
            }
        }
        Node::Bounds { base, lower, upper } => {
            let lower = match lower.as_ref() {
                Node::Group(nodes) if nodes.is_empty() => None,
                other => Some(other),
            };
            match base.as_ref() {
                Node::Command(word) => match symbol_for(word) {
                    Some((command, _)) if is_nary(command) => {
                        nary(command, lower, upper.as_deref(), upright, out)
                    }
                    _ => {
                        out.push_str("<m:limLow><m:e>");
                        run(word, true, out);
                        out.push_str("</m:e><m:lim>");
                        if let Some(node) = lower {
                            emit(node, upright, out);
                        }
                        out.push_str("</m:lim></m:limLow>");
                    }
                },
                other => {
                    out.push_str("<m:sSubSup>");
                    wrap("e", other, upright, out);
                    out.push_str("<m:sub>");
                    if let Some(node) = lower {
                        emit(node, upright, out);
                    }
                    out.push_str("</m:sub><m:sup>");
                    if let Some(node) = upper {
                        emit(node, upright, out);
                    }
                    out.push_str("</m:sup></m:sSubSup>");
                }
            }
        }
        Node::Delimited { open, body, close } => {
            let mut inner = String::new();
            emit(body, upright, &mut inner);
            delimited(delimiter(open), delimiter(close), &inner, out);
        }
        Node::Matrix { env, rows } => {
            let mut inner = String::new();
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
            inner.push_str(&format!(
                "<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val=\"{columns}\"/><m:mcJc m:val=\"center\"/></m:mcPr></m:mc></m:mcs></m:mPr>"
            ));
            for row in rows {
                inner.push_str("<m:mr>");
                for column in 0..columns {
                    inner.push_str("<m:e>");
                    if let Some(cell) = row.get(column) {
                        emit(cell, upright, &mut inner);
                    }
                    inner.push_str("</m:e>");
                }
                inner.push_str("</m:mr>");
            }
            inner.push_str("</m:m>");
            match env.as_str() {
                "pmatrix" => delimited("(", ")", &inner, out),
                "bmatrix" => delimited("[", "]", &inner, out),
                "vmatrix" => delimited("|", "|", &inner, out),
                "cases" => delimited("{", "", &inner, out),
                _ => out.push_str(&inner),
            }
        }
        Node::Binom(a, b) => {
            let mut inner = String::from("<m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr>");
            wrap("num", a, upright, &mut inner);
            wrap("den", b, upright, &mut inner);
            inner.push_str("</m:f>");
            delimited("(", ")", &inner, out);
        }
        Node::Font(font, target) => emit(target, font == "mathrm" || upright, out),
    }
}

// ---------------------------------------------------------------------------
// OMML -> EqEdit script
// ---------------------------------------------------------------------------

/// Converts an `m:oMath` element to an EqEdit script.
pub(crate) fn to_script(math: &Element) -> String {
    let mut out = String::new();
    script_children(math, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn script_children(element: &Element, out: &mut String) {
    for child in element.elements() {
        script_element(child, out);
    }
}

fn group(element: Option<&Element>, out: &mut String) {
    out.push_str(" {");
    if let Some(element) = element {
        script_children(element, out);
    }
    out.push_str("} ");
}

fn text_to_script(text: &str, out: &mut String) {
    for c in text.chars() {
        let mut buffer = [0u8; 4];
        let glyph: &str = c.encode_utf8(&mut buffer);
        if let Some(entry) = SYMBOLS.iter().find(|entry| entry.1 == glyph) {
            out.push(' ');
            out.push_str(entry.2);
            out.push(' ');
        } else {
            match c {
                '\u{2009}' => out.push_str(" ` "),
                ' ' | '\u{a0}' => out.push_str(" ~ "),
                '{' => out.push_str(" left { "),
                '}' => out.push_str(" right } "),
                '−' => out.push('-'),
                '#' | '&' | '^' | '_' | '`' | '~' => {}
                other => out.push(other),
            }
        }
    }
}

fn property<'a>(element: &'a Element, properties: &str, name: &str) -> Option<&'a str> {
    element.child(properties)?.child(name)?.attribute("val")
}

fn flag(element: &Element, properties: &str, name: &str) -> bool {
    property(element, properties, name).is_some_and(|value| value != "0" && value != "off")
}

fn matrix_rows(matrix: &Element, out: &mut String) {
    for (r, row) in matrix.children_named("mr").enumerate() {
        if r > 0 {
            out.push_str(" # ");
        }
        for (c, cell) in row.children_named("e").enumerate() {
            if c > 0 {
                out.push_str(" & ");
            }
            script_children(cell, out);
        }
    }
}

fn script_element(element: &Element, out: &mut String) {
    match element.name.as_str() {
        "r" => {
            for t in element.children_named("t") {
                out.push(' ');
                text_to_script(&t.text(), out);
            }
        }
        "f" => {
            let no_bar = property(element, "fPr", "type") == Some("noBar");
            out.push_str(" {");
            group(element.child("num"), out);
            out.push_str(if no_bar { "atop" } else { "over" });
            group(element.child("den"), out);
            out.push_str("} ");
        }
        "sSup" => {
            group(element.child("e"), out);
            out.push('^');
            group(element.child("sup"), out);
        }
        "sSub" => {
            group(element.child("e"), out);
            out.push('_');
            group(element.child("sub"), out);
        }
        "sSubSup" => {
            group(element.child("e"), out);
            out.push('_');
            group(element.child("sub"), out);
            out.push('^');
            group(element.child("sup"), out);
        }
        "rad" => {
            let degree = element
                .child("deg")
                .filter(|deg| deg.elements().next().is_some());
            if flag(element, "radPr", "degHide") || degree.is_none() {
                out.push_str(" sqrt");
            } else {
                out.push_str(" root");
                group(degree, out);
                out.push_str("of");
            }
            group(element.child("e"), out);
        }
        "nary" => {
            let glyph = property(element, "naryPr", "chr").unwrap_or("∫");
            out.push(' ');
            text_to_script(glyph, out);
            let lower = element
                .child("sub")
                .filter(|sub| sub.elements().next().is_some());
            let upper = element
                .child("sup")
                .filter(|sup| sup.elements().next().is_some());
            if lower.is_some() && !flag(element, "naryPr", "subHide") {
                out.push_str("from");
                group(lower, out);
            }
            if upper.is_some() && !flag(element, "naryPr", "supHide") {
                out.push_str("to");
                group(upper, out);
            }
            if let Some(body) = element.child("e") {
                script_children(body, out);
            }
        }
        "d" => {
            let open = property(element, "dPr", "begChr").unwrap_or("(");
            let close = property(element, "dPr", "endChr").unwrap_or(")");
            let parts: Vec<&Element> = element.children_named("e").collect();
            let only_matrix = match parts.as_slice() {
                [part] => {
                    let mut children = part.elements();
                    match (children.next(), children.next()) {
                        (Some(first), None) if first.name == "m" => Some(first),
                        _ => None,
                    }
                }
                _ => None,
            };
            let environment = match (open, close) {
                ("(", ")") => Some("pmatrix"),
                ("[", "]") => Some("bmatrix"),
                ("|", "|") => Some("dmatrix"),
                ("{", "") => Some("cases"),
                _ => None,
            };
            if let (Some(matrix), Some(environment)) = (only_matrix, environment) {
                out.push(' ');
                out.push_str(environment);
                out.push_str(" {");
                matrix_rows(matrix, out);
                out.push_str("} ");
                return;
            }
            let side = |value: &str| {
                if value.is_empty() {
                    "none".to_string()
                } else {
                    value.to_string()
                }
            };
            out.push_str(" left ");
            out.push_str(&side(open));
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    out.push_str(" | ");
                }
                group(Some(part), out);
            }
            out.push_str(" right ");
            out.push_str(&side(close));
            out.push(' ');
        }
        "m" => {
            out.push_str(" matrix {");
            matrix_rows(element, out);
            out.push_str("} ");
        }
        "eqArr" => {
            out.push_str(" matrix {");
            for (i, row) in element.children_named("e").enumerate() {
                if i > 0 {
                    out.push_str(" # ");
                }
                script_children(row, out);
            }
            out.push_str("} ");
        }
        "acc" => {
            let mark = property(element, "accPr", "chr").unwrap_or("\u{302}");
            let word = ACCENTS
                .iter()
                .find(|entry| entry.1 == mark)
                .map_or("hat", |entry| entry.2);
            out.push(' ');
            out.push_str(word);
            group(element.child("e"), out);
        }
        "bar" => {
            let under = property(element, "barPr", "pos") != Some("top");
            out.push_str(if under { " underline" } else { " bar" });
            group(element.child("e"), out);
        }
        "groupChr" => {
            let under = property(element, "groupChrPr", "pos") != Some("top");
            out.push_str(if under { " underbrace" } else { " overbrace" });
            group(element.child("e"), out);
        }
        "func" => {
            if let Some(name) = element.child("fName") {
                script_children(name, out);
            }
            if let Some(body) = element.child("e") {
                script_children(body, out);
            }
        }
        "limLow" | "limUpp" => {
            if let Some(base) = element.child("e") {
                script_children(base, out);
            }
            out.push_str(if element.name == "limLow" {
                "from"
            } else {
                "to"
            });
            group(element.child("lim"), out);
        }
        name if name.ends_with("Pr") => {}
        _ => script_children(element, out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn omml(script: &str) -> String {
        from_script(script).unwrap_or_else(|| panic!("not converted: {script}"))
    }

    fn script_of(math: &str) -> String {
        let xml = format!("<r xmlns:m=\"m\" xmlns:w=\"w\">{math}</r>");
        to_script(&crate::read::xml::parse(xml.as_bytes()).unwrap())
    }

    /// Script -> OMML -> script -> OMML gives the same OMML, so nothing is lost on the
    /// way back.
    #[test]
    fn common_constructs_survive_both_directions() {
        for script in [
            "a over b",
            "sqrt {x+1}",
            "root 3 of {x}",
            "x^2 + y_1 + z_i^2",
            "sum _{k=1} ^{n} k",
            "int _0 ^1 f(x) dx",
            "lim _{x->0} f(x)",
            "left ( a over b right )",
            "matrix{a & b # c & d}",
            "pmatrix{1 & 0 # 0 & 1}",
            "cases{x & x>0 # -x & x<0}",
            "alpha + beta LEQ GAMMA times inf",
            "bar {AB} + vec {v} + hat {y}",
        ] {
            let first = omml(script);
            let again = omml(&script_of(&first));
            println!("{script}\t{first}");
            assert_eq!(again, first, "{script} -> {}", script_of(&first));
        }
    }
}
