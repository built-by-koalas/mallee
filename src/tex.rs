//! TeX as it reads in plain type: `\frac{m^2}{2p}` is m²/2p, `\Delta p \cdot L` is Δp · L. Greek, operators,
//! arrows, fractions, roots, super- and subscripts (in Unicode where every character has one, else ^(…) and _(…)),
//! \text and the font commands' words as they are. What it does not know it leaves as written, less the \.
// ponytail: no layout (stacked fractions, matrices, big operators with limits); a TeX engine if that is wanted

/// TeX, in Unicode.
pub fn plain(tex: &str) -> String {
    let chars: Vec<char> = tex.chars().collect();
    let mut i = 0;
    let out = expr(&chars, &mut i, false);
    // spacing commands leave runs of spaces
    out.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// What follows, up to a closing } (when `group`) or the end.
fn expr(c: &[char], i: &mut usize, group: bool) -> String {
    let mut out = String::new();
    while *i < c.len() {
        let ch = c[*i];
        match ch {
            '}' if group => {
                *i += 1;
                return out;
            }
            '{' => {
                *i += 1;
                out.push_str(&expr(c, i, true));
            }
            '^' | '_' => {
                *i += 1;
                let arg = arg(c, i);
                out.push_str(&script(&arg, ch == '^'));
            }
            '\\' => {
                *i += 1;
                out.push_str(&command(c, i));
            }
            '~' => {
                out.push(' ');
                *i += 1;
            }
            // spaces typed are not spaces in math: the operators space themselves
            ' ' | '\n' | '\t' => *i += 1,
            '=' | '<' | '>' | '+' | '-' => {
                // a sign (at the start, after an operator or a bracket) stays close
                let sign = out.trim_end().chars().last().is_none_or(|l| "(=+-<>≈≤≥→·×".contains(l));
                if sign { out.push(ch) } else { out.push_str(&format!(" {ch} ")) }
                *i += 1;
            }
            _ => {
                out.push(ch);
                *i += 1;
            }
        }
    }
    out
}

/// One argument: a {group}, a \command, or one character.
fn arg(c: &[char], i: &mut usize) -> String {
    while *i < c.len() && c[*i] == ' ' {
        *i += 1;
    }
    match c.get(*i) {
        Some('{') => {
            *i += 1;
            expr(c, i, true)
        }
        Some('\\') => {
            *i += 1;
            command(c, i)
        }
        Some(&ch) => {
            *i += 1;
            ch.to_string()
        }
        None => String::new(),
    }
}

fn command(c: &[char], i: &mut usize) -> String {
    let start = *i;
    while *i < c.len() && c[*i].is_ascii_alphabetic() {
        *i += 1;
    }
    let name: String = c[start..*i].iter().collect();
    // spaces after a command's name end it; they are not text
    if !name.is_empty() {
        while *i < c.len() && c[*i] == ' ' {
            *i += 1;
        }
    }
    if name.is_empty() {
        // \, \; \! \  and escaped characters
        let Some(&ch) = c.get(*i) else { return String::new() };
        *i += 1;
        return match ch {
            ',' | ';' | ':' | ' ' => " ".into(),
            '!' => String::new(),
            '\\' => " ".into(),
            other => other.to_string(),
        };
    }
    match name.as_str() {
        "frac" | "dfrac" | "tfrac" => {
            let (a, b) = (arg(c, i), arg(c, i));
            format!("{}/{}", wrap(&a), wrap(&b))
        }
        "sqrt" => {
            let a = arg(c, i);
            if a.chars().count() == 1 { format!("√{a}") } else { format!("√({a})") }
        }
        // words: as written, spaces and all
        "text" | "textrm" | "mbox" => {
            while *i < c.len() && c[*i] == ' ' {
                *i += 1;
            }
            if c.get(*i) != Some(&'{') {
                return String::new();
            }
            let (start, mut depth) = (*i + 1, 0);
            while *i < c.len() {
                match c[*i] {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                *i += 1;
            }
            let words: String = c[start..(*i).min(c.len())].iter().collect();
            *i += 1;
            format!(" {} ", words.trim())
        }
        "mathrm" | "mathbf" | "mathit" | "mathsf" | "mathtt" | "textbf" | "textit" | "operatorname" | "mathcal" | "mathbb" | "boldsymbol" | "vec" | "hat" | "bar" | "tilde" | "overline" => {
            let a = arg(c, i);
            match name.as_str() {
                "vec" => format!("{a}\u{20D7}"),
                "hat" => format!("{a}\u{302}"),
                "bar" | "overline" => format!("{a}\u{305}"),
                "tilde" => format!("{a}\u{303}"),
                "mathbb" => a.chars().map(|ch| match ch { 'R' => 'ℝ', 'N' => 'ℕ', 'Z' => 'ℤ', 'Q' => 'ℚ', 'C' => 'ℂ', o => o }).collect(),
                _ => a,
            }
        }
        "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "displaystyle" | "limits" => String::new(),
        "quad" | "qquad" => "  ".into(),
        _ => symbol(&name).map_or_else(|| name.clone(), String::from),
    }
}

/// A fraction's side: as it is when it is one thing, else in brackets.
fn wrap(s: &str) -> String {
    let s = s.trim();
    if s.chars().all(|c| c.is_alphanumeric() || "²³¹⁰⁴⁵⁶⁷⁸⁹.".contains(c)) || (s.starts_with('(') && s.ends_with(')')) { s.to_string() } else { format!("({s})") }
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α", "beta" => "β", "gamma" => "γ", "delta" => "δ", "epsilon" | "varepsilon" => "ε", "zeta" => "ζ", "eta" => "η",
        "theta" | "vartheta" => "θ", "iota" => "ι", "kappa" => "κ", "lambda" => "λ", "mu" => "μ", "nu" => "ν", "xi" => "ξ", "pi" => "π",
        "rho" => "ρ", "sigma" => "σ", "tau" => "τ", "upsilon" => "υ", "phi" | "varphi" => "φ", "chi" => "χ", "psi" => "ψ", "omega" => "ω",
        "Gamma" => "Γ", "Delta" => "Δ", "Theta" => "Θ", "Lambda" => "Λ", "Xi" => "Ξ", "Pi" => "Π", "Sigma" => "Σ", "Phi" => "Φ", "Psi" => "Ψ", "Omega" => "Ω",
        "hbar" => "ℏ", "ell" => "ℓ", "infty" => "∞", "partial" => "∂", "nabla" => "∇",
        "cdot" => " · ", "times" => " × ", "div" => " ÷ ", "pm" => " ± ", "mp" => " ∓ ", "ast" => "∗", "circ" => "∘",
        "approx" => " ≈ ", "sim" => " ~ ", "simeq" => " ≃ ", "propto" => " ∝ ", "equiv" => " ≡ ", "neq" | "ne" => " ≠ ",
        "le" | "leq" => " ≤ ", "ge" | "geq" => " ≥ ", "ll" => " ≪ ", "gg" => " ≫ ",
        "to" | "rightarrow" => " → ", "leftarrow" | "gets" => " ← ", "Rightarrow" | "implies" => " ⇒ ", "Leftrightarrow" | "iff" => " ⇔ ", "mapsto" => " ↦ ",
        "in" => " ∈ ", "notin" => " ∉ ", "subset" => " ⊂ ", "subseteq" => " ⊆ ", "cup" => " ∪ ", "cap" => " ∩ ", "emptyset" | "varnothing" => "∅",
        "forall" => "∀", "exists" => "∃", "neg" | "lnot" => "¬", "land" | "wedge" => " ∧ ", "lor" | "vee" => " ∨ ",
        "sum" => "Σ", "prod" => "Π", "int" => "∫", "oint" => "∮", "langle" => "⟨", "rangle" => "⟩", "lvert" | "rvert" | "vert" | "mid" => "|",
        "dots" | "ldots" | "cdots" => "…", "degree" => "°", "prime" => "′", "angle" => "∠", "perp" => "⊥", "parallel" => "∥",
        "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "max" | "min" | "lim" | "det" | "dim" => return None,
        _ => return None,
    })
}

/// A super- or subscript: in Unicode when every character has one, else ^(…) or _(…).
fn script(s: &str, up: bool) -> String {
    const SUP: [(char, char); 22] = [('0', '⁰'), ('1', '¹'), ('2', '²'), ('3', '³'), ('4', '⁴'), ('5', '⁵'), ('6', '⁶'), ('7', '⁷'), ('8', '⁸'), ('9', '⁹'), ('+', '⁺'), ('-', '⁻'), ('=', '⁼'), ('(', '⁽'), (')', '⁾'), ('n', 'ⁿ'), ('i', 'ⁱ'), ('x', 'ˣ'), ('y', 'ʸ'), ('a', 'ᵃ'), ('b', 'ᵇ'), ('T', 'ᵀ')];
    const SUB: [(char, char); 22] = [('0', '₀'), ('1', '₁'), ('2', '₂'), ('3', '₃'), ('4', '₄'), ('5', '₅'), ('6', '₆'), ('7', '₇'), ('8', '₈'), ('9', '₉'), ('+', '₊'), ('-', '₋'), ('=', '₌'), ('(', '₍'), (')', '₎'), ('a', 'ₐ'), ('e', 'ₑ'), ('i', 'ᵢ'), ('j', 'ⱼ'), ('k', 'ₖ'), ('n', 'ₙ'), ('x', 'ₓ')];
    let table: &[(char, char)] = if up { &SUP } else { &SUB };
    let s: String = s.chars().filter(|c| *c != ' ').collect();
    let s = s.as_str();
    let mapped: Option<String> = s.chars().map(|c| table.iter().find(|(a, _)| *a == c).map(|(_, b)| *b)).collect();
    match mapped {
        Some(m) if !m.is_empty() => m,
        _ if s.chars().count() == 1 => format!("{}{s}", if up { "^" } else { "_" }),
        _ => format!("{}({s})", if up { "^" } else { "_" }),
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn tex_reads_as_plain_type() {
        assert_eq!(plain(r"E \approx p + \frac{m^2}{2p}"), "E ≈ p + m²/2p");
        assert_eq!(plain(r"\Delta p \cdot L"), "Δp · L");
        assert_eq!(plain(r"\hbar = c = 1"), "ℏ = c = 1");
        assert_eq!(plain(r"2\pi"), "2π");
        assert_eq!(plain(r"L_{osc} = \frac{4\pi E}{\Delta m^2}"), "L_(osc) = 4πE/Δm²");
        assert_eq!(plain(r"x_1 + x_n"), "x₁ + xₙ");
        assert_eq!(plain(r"\sqrt{a^2 + b^2}"), "√(a² + b²)");
        assert_eq!(plain(r"\text{if } x \le 0"), "if x ≤ 0");
        assert_eq!(plain(r"\left( \frac{1}{2} \right)"), "(1/2)");
        assert_eq!(plain(r"x^{-1} - 1 = -y"), "x⁻¹ - 1 = -y");
        assert_eq!(plain(r"\mathbb{R}^n"), "ℝⁿ");
        assert_eq!(plain(r"e^{i\theta}"), "e^(iθ)");
    }
}
