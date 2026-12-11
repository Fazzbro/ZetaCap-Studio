//! Automatic Unicode Malayalam (`U+0D00..=U+0D7F`) to FML / ML-TT ASCII encoding converter
//! for stylized Kerala video-editor fonts (e.g. `Malayalam-Editor-*`, `FML-*`, `ML-TT*`).

const VIRAMA: char = '\u{0D4D}';
const ZWJ: char = '\u{200D}';
const ZWNJ: char = '\u{200C}';

/// Returns `true` when `text` contains any Unicode Malayalam character (`U+0D00..=U+0D7F`).
pub fn contains_malayalam_unicode(text: &str) -> bool {
    text.chars().any(|c| ('\u{0D00}'..='\u{0D7F}').contains(&c))
}

fn is_consonant(ch: char) -> bool {
    matches!(ch, '\u{0D15}'..='\u{0D39}' | '\u{0D3A}')
}

fn base_consonant_fml(ch: char) -> Option<&'static str> {
    match ch {
        '\u{0D15}' => Some("I"),  // ക
        '\u{0D16}' => Some("J"),  // ഖ
        '\u{0D17}' => Some("K"),  // ഗ
        '\u{0D18}' => Some("L"),  // ഘ
        '\u{0D19}' => Some("M"),  // ങ
        '\u{0D1A}' => Some("N"),  // ച
        '\u{0D1B}' => Some("O"),  // ഛ
        '\u{0D1C}' => Some("P"),  // ജ
        '\u{0D1D}' => Some("Q"),  // ഝ
        '\u{0D1E}' => Some("R"),  // ഞ
        '\u{0D1F}' => Some("S"),  // ട
        '\u{0D20}' => Some("T"),  // ഠ
        '\u{0D21}' => Some("U"),  // ഡ
        '\u{0D22}' => Some("V"),  // ഢ
        '\u{0D23}' => Some("W"),  // ണ
        '\u{0D24}' => Some("X"),  // ത
        '\u{0D25}' => Some("Y"),  // ഥ
        '\u{0D26}' => Some("Z"),  // ദ
        '\u{0D27}' => Some("["),  // ധ
        '\u{0D28}' => Some("\\"), // ന
        '\u{0D29}' => Some("\\"), // ഩ
        '\u{0D2A}' => Some("]"),  // പ
        '\u{0D2B}' => Some("^"),  // ഫ
        '\u{0D2C}' => Some("_"),  // ബ
        '\u{0D2D}' => Some("`"),  // ഭ
        '\u{0D2E}' => Some("a"),  // മ
        '\u{0D2F}' => Some("b"),  // യ
        '\u{0D30}' => Some("c"),  // ര
        '\u{0D31}' => Some("d"),  // റ
        '\u{0D32}' => Some("e"),  // ല
        '\u{0D33}' => Some("f"),  // ള
        '\u{0D34}' => Some("g"),  // ഴ
        '\u{0D35}' => Some("h"),  // വ
        '\u{0D36}' => Some("i"),  // ശ
        '\u{0D37}' => Some("j"),  // ഷ
        '\u{0D38}' => Some("k"),  // സ
        '\u{0D39}' => Some("l"),  // ഹ
        _ => None,
    }
}

fn ligature_pair_fml(c1: char, c2: char) -> Option<&'static str> {
    match (c1, c2) {
        ('ക', 'ക') => Some("\u{00A1}"), // ക്ക
        ('ക', 'ല') => Some("\u{00A2}"), // ക്ല
        ('ക', 'ഷ') => Some("\u{00A3}"), // ക്ഷ
        ('ക', 'ത') => Some("\u{00CE}"), // ക്ത
        ('ഗ', 'ഗ') => Some("\u{00A4}"), // ഗ്ഗ
        ('ഗ', 'ല') => Some("\u{00A5}"), // ഗ്ല
        ('ഗ', 'മ') => Some("\u{00DC}"), // ഗ്മ
        ('ഗ', 'ന') => Some("\u{00E1}"), // ഗ്ന
        ('ങ', 'ക') => Some("\u{00A6}"), // ങ്ക
        ('ങ', 'ങ') => Some("\u{00A7}"), // ങ്ങ
        ('ച', 'ച') => Some("\u{00A8}"), // ച്ച
        ('ച', 'ഛ') => Some("\u{00D1}"), // ച്ഛ
        ('ജ', 'ജ') => Some("\u{00D6}"), // ജ്ജ
        ('ജ', 'ഞ') => Some("\u{00DA}"), // ജ്ഞ
        ('ഞ', 'ജ') => Some("\u{00A9}"), // ഞ്ജ
        ('ഞ', 'ഞ') => Some("\u{00AA}"), // ഞ്ഞ
        ('ട', 'ട') => Some("\u{00AB}"), // ട്ട
        ('ഡ', 'ഡ') => Some("\u{00D4}"), // ഡ്ഡ
        ('ണ', 'ട') => Some("\u{00AD}"), // ണ്ട
        ('ണ', 'ഡ') => Some("\u{00DE}"), // ണ്ഡ
        ('ണ', 'ണ') => Some("\u{00AE}"), // ണ്ണ
        ('ണ', 'മ') => Some("\u{00D7}"), // ണ്മ
        ('ത', 'ത') => Some("\u{00AF}"), // ത്ത
        ('ത', 'ഥ') => Some("\u{00B0}"), // ത്ഥ
        ('ത', 'ഭ') => Some("\u{00DB}"), // ത്ഭ
        ('ത', 'മ') => Some("\u{00D9}"), // ത്മ
        ('ത', 'ന') => Some("\u{00DF}"), // ത്ന
        ('ത', 'സ') => Some("\u{00D5}"), // ത്സ
        ('ദ', 'ദ') => Some("\u{00B1}"), // ദ്ദ
        ('ദ', 'ധ') => Some("\u{00B2}"), // ദ്ധ
        ('ന', 'ത') => Some("\u{00B4}"), // ന്ത
        ('ന', 'ദ') => Some("\u{00B5}"), // ന്ദ
        ('ന', 'ന') => Some("\u{00B6}"), // ന്ന
        ('ന', 'മ') => Some("\u{00B7}"), // ന്മ
        ('ന', 'റ') => Some("\u{00E2}"), // ന്റ
        ('പ', 'പ') => Some("\u{00B8}"), // പ്പ
        ('പ', 'ല') => Some("\u{00B9}"), // പ്ല
        ('ബ', 'ബ') => Some("\u{00BA}"), // ബ്ബ
        ('ബ', 'ദ') => Some("\u{00CF}"), // ബ്ദ
        ('ബ', 'ധ') => Some("\u{00D0}"), // ബ്ധ
        ('ബ', 'ല') => Some("\u{00BB}"), // ബ്ല
        ('മ', 'പ') => Some("\u{00BC}"), // മ്പ
        ('മ', 'മ') => Some("\u{00BD}"), // മ്മ
        ('മ', 'ല') => Some("\u{00BE}"), // മ്ല
        ('യ', 'യ') => Some("\u{00BF}"), // യ്യ
        ('റ', 'റ') => Some("\u{00C1}"), // റ്റ
        ('ല', 'ല') => Some("\u{00C3}"), // ല്ല
        ('ള', 'ള') => Some("\u{00C5}"), // ള്ള
        ('വ', 'വ') => Some("\u{00C6}"), // വ്വ
        ('ശ', 'ച') => Some("\u{00DD}"), // ശ്ച
        ('ശ', 'ല') => Some("\u{00C7}"), // ശ്ല
        ('ശ', 'ശ') => Some("\u{00C8}"), // ശ്ശ
        ('ഷ', 'ട') => Some("\u{00E3}"), // ഷ്ട
        ('സ', 'ഥ') => Some("\u{00D8}"), // സ്ഥ
        ('സ', 'ല') => Some("\u{00CA}"), // സ്ല
        ('സ', 'സ') => Some("\u{00C9}"), // സ്സ
        ('ഹ', 'മ') => Some("\u{00D3}"), // ഹ്മ
        ('ഹ', 'ല') => Some("\u{00CB}"), // ഹ്ല
        _ => None,
    }
}

fn chillu_fml(ch: char) -> Option<&'static str> {
    match ch {
        '\u{0D7A}' => Some("\u{00AC}"), // ൺ
        '\u{0D7B}' => Some("\u{00B3}"), // ൻ
        '\u{0D7C}' => Some("\u{00C0}"), // ർ
        '\u{0D7D}' => Some("\u{00C2}"), // ൽ
        '\u{0D7E}' => Some("\u{00C4}"), // ൾ
        '\u{0D7F}' => Some("Iv"),       // ൿ
        _ => None,
    }
}

fn legacy_chillu_from_consonant(ch: char) -> Option<&'static str> {
    match ch {
        'ണ' => Some("\u{00AC}"),
        'ന' => Some("\u{00B3}"),
        'ര' | 'റ' => Some("\u{00C0}"),
        'ല' => Some("\u{00C2}"),
        'ള' => Some("\u{00C4}"),
        'ക' => Some("Iv"),
        _ => None,
    }
}

fn independent_vowel_fml(ch: char) -> Option<&'static str> {
    match ch {
        'അ' => Some("A"),
        'ആ' => Some("B"),
        'ഇ' => Some("C"),
        'ഈ' => Some("Cu"),
        'ഉ' => Some("D"),
        'ഊ' => Some("E"),
        'ഋ' => Some("Cr"),
        'എ' => Some("F"),
        'ഏ' => Some("G"),
        'ഐ' => Some("sF"),
        'ഒ' => Some("H"),
        'ഓ' => Some("Hm"),
        'ഔ' => Some("Hu"),
        _ => None,
    }
}

fn is_vowel_sign(ch: char) -> bool {
    matches!(
        ch,
        '\u{0D3E}'..='\u{0D44}' | '\u{0D46}'..='\u{0D48}' | '\u{0D4A}'..='\u{0D4C}' | '\u{0D57}'
    )
}

fn split_vowel_sign_fml(ch: char) -> (&'static str, &'static str) {
    match ch {
        '\u{0D3E}' => ("", "m"),   // ാ
        '\u{0D3F}' => ("", "n"),   // ി
        '\u{0D40}' => ("", "o"),   // ീ
        '\u{0D41}' => ("", "p"),   // ു
        '\u{0D42}' => ("", "q"),   // ൂ
        '\u{0D43}' => ("", "r"),   // ൃ
        '\u{0D44}' => ("", "r"),   // ൄ
        '\u{0D46}' => ("s", ""),   // െ
        '\u{0D47}' => ("t", ""),   // േ
        '\u{0D48}' => ("ss", ""),  // ൈ
        '\u{0D4A}' => ("s", "m"),  // ൊ
        '\u{0D4B}' => ("t", "m"),  // ോ
        '\u{0D4C}' => ("s", "u"),  // ൌ
        '\u{0D57}' => ("", "u"),   // ൗ
        _ => ("", ""),
    }
}

/// Converts Unicode Malayalam substrings inside `text` to visual FML/ML-TT ASCII sequences
/// while preserving Latin words, digits, punctuation, and whitespace untouched.
pub fn unicode_to_fml(text: &str) -> String {
    if !contains_malayalam_unicode(text) {
        return text.to_string();
    }

    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(text.len() * 2);
    let mut i = 0;

    while i < len {
        let ch = chars[i];

        // 1. Chillu N followed by ് + റ => ന്റ (e.g., ൻ്റ)
        if ch == '\u{0D7B}' && i + 2 < len && chars[i + 1] == VIRAMA && chars[i + 2] == 'റ' {
            let mut body = String::from("\u{00E2}");
            i += 3;
            append_trailing_marks(&chars, &mut i, &mut body, &mut out);
            continue;
        }

        // 2. Direct chillu codepoints
        if let Some(fml) = chillu_fml(ch) {
            out.push_str(fml);
            i += 1;
            continue;
        }

        // 3. Independent vowels
        if let Some(fml) = independent_vowel_fml(ch) {
            out.push_str(fml);
            i += 1;
            continue;
        }

        // 4. Anusvara / Visarga / Virama / standalone signs
        if ch == '\u{0D02}' {
            out.push('w');
            i += 1;
            continue;
        }
        if ch == '\u{0D03}' {
            out.push('x');
            i += 1;
            continue;
        }
        if ch == VIRAMA {
            out.push('v');
            i += 1;
            continue;
        }
        if ch == ZWJ || ch == ZWNJ {
            i += 1;
            continue;
        }
        if is_vowel_sign(ch) {
            let (pre, post) = split_vowel_sign_fml(ch);
            out.push_str(pre);
            out.push_str(post);
            i += 1;
            continue;
        }

        // 5. Consonant-headed akshara / conjunct cluster
        if is_consonant(ch) {
            // Check legacy ZWJ chillu: C + ് + ZWJ
            if i + 2 < len && chars[i + 1] == VIRAMA && chars[i + 2] == ZWJ {
                if let Some(chillu) = legacy_chillu_from_consonant(ch) {
                    out.push_str(chillu);
                    i += 3;
                    continue;
                }
            }

            let mut pre_ra = false;
            let mut body = String::new();
            let mut post_medials = String::new();

            // Consume chained consonants / conjuncts inside one visual cluster
            let mut cur = ch;
            i += 1;
            loop {
                // Stop if not followed by VIRAMA + consonant
                if !(i + 1 < len && chars[i] == VIRAMA && is_consonant(chars[i + 1])) {
                    body.push_str(base_consonant_fml(cur).unwrap_or(""));
                    break;
                }

                let next = chars[i + 1];
                // Check post-base medials (`്യ`, `്ര`, `്വ`) ONLY if not further chained by a ligature
                if next == 'ര' && (i + 2 >= len || chars[i + 2] != VIRAMA) && cur != 'റ' {
                    body.push_str(base_consonant_fml(cur).unwrap_or(""));
                    pre_ra = true;
                    i += 2;
                    break;
                }
                if next == 'യ' && cur != 'യ' && !(i + 2 < len && chars[i + 2] == VIRAMA) {
                    body.push_str(base_consonant_fml(cur).unwrap_or(""));
                    post_medials.push('y');
                    i += 2;
                    break;
                }
                if next == 'വ' && cur != 'വ' && !(i + 2 < len && chars[i + 2] == VIRAMA) {
                    body.push_str(base_consonant_fml(cur).unwrap_or(""));
                    post_medials.push('{');
                    i += 2;
                    break;
                }

                // Check two-consonant ligature (unless ZWJ/ZWNJ blocks ligation)
                if let Some(lig) = ligature_pair_fml(cur, next) {
                    body.push_str(lig);
                    i += 2;
                    // Check if the ligature itself is immediately followed by `്ര`, `്യ`, `്വ`
                    while i + 1 < len && chars[i] == VIRAMA {
                        let m = chars[i + 1];
                        if m == 'ര' && !pre_ra {
                            pre_ra = true;
                            i += 2;
                        } else if m == 'യ' {
                            post_medials.push('y');
                            i += 2;
                        } else if m == 'വ' {
                            post_medials.push('{');
                            i += 2;
                        } else if m == 'ല' && cur == 'ക' && next == 'ഷ' {
                            break;
                        } else {
                            break;
                        }
                    }
                    break;
                }

                // Fallback: emit consonant + virama (`v`) and continue with `next`
                body.push_str(base_consonant_fml(cur).unwrap_or(""));
                body.push('v');
                cur = next;
                i += 2;
            }

            // Combine pre_ra (`z`), body, post_medials (`y`/`{`)
            let mut full_body = String::new();
            if pre_ra {
                full_body.push('z');
            }
            full_body.push_str(&body);
            full_body.push_str(&post_medials);

            append_trailing_marks(&chars, &mut i, &mut full_body, &mut out);
            continue;
        }

        // Non-Malayalam character (Latin, digit, punctuation, whitespace)
        out.push(ch);
        i += 1;
    }

    out
}

fn append_trailing_marks(chars: &[char], i: &mut usize, body: &mut String, out: &mut String) {
    let mut pre_vowel = "";
    let mut post_vowel = "";
    let mut has_virama = false;

    if *i < chars.len() {
        let mark = chars[*i];
        if is_vowel_sign(mark) {
            let (pre, post) = split_vowel_sign_fml(mark);
            pre_vowel = pre;
            post_vowel = post;
            *i += 1;
            // Support െ + ൗ / െ + ാ split codepoints if NFD-like decomposed
            if mark == '\u{0D46}' && *i < chars.len() {
                if chars[*i] == '\u{0D3E}' {
                    post_vowel = "m";
                    *i += 1;
                } else if chars[*i] == '\u{0D57}' {
                    post_vowel = "u";
                    *i += 1;
                }
            } else if mark == '\u{0D47}' && *i < chars.len() && chars[*i] == '\u{0D3E}' {
                post_vowel = "m";
                *i += 1;
            }
        } else if mark == VIRAMA && (*i + 1 >= chars.len() || !is_consonant(chars[*i + 1])) {
            has_virama = true;
            *i += 1;
            if *i < chars.len() && (chars[*i] == ZWJ || chars[*i] == ZWNJ) {
                *i += 1;
            }
        }
    }

    out.push_str(pre_vowel);
    out.push_str(body);
    out.push_str(post_vowel);
    if has_virama {
        out.push('v');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_malayalam_unicode_transcript_words_to_fml() {
        assert_eq!(unicode_to_fml("നിങ്ങൾ"), "\\n\u{00A7}\u{00C4}");
        assert_eq!(unicode_to_fml("ഇപ്പോഴും"), "Ct\u{00B8}mgpw");
        assert_eq!(unicode_to_fml("കീബോർഡ്"), "Iot_m\u{00C0}Uv");
        assert_eq!(unicode_to_fml("വെച്ചാണോ"), "sh\u{00A8}mtWm");
        assert_eq!(unicode_to_fml("ടൈപ്പ്"), "ssS\u{00B8}v");
        assert_eq!(unicode_to_fml("ചെയ്യാറ്?"), "sN\u{00BF}mdv?");
        assert_eq!(unicode_to_fml("കൺട്രോൾ"), "I\u{00AC}tzSm\u{00C4}");
        assert_eq!(unicode_to_fml("വിൻഡോസ്"), "hn\u{00B3}tUmkv");
        assert_eq!(unicode_to_fml("Hello AI 2026"), "Hello AI 2026");
    }
}
