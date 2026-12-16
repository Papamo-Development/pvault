use super::*;
fn sample(n: usize) -> Result<usize, &'static str> {
    let mut buf = [0; 4];
    let bound = n as u32;
    let limit = u32::MAX - u32::MAX % bound;
    loop {
        getrandom::fill(&mut buf).map_err(|_| "Secure randomness unavailable.")?;
        let r = u32::from_le_bytes(buf);
        if r < limit {
            return Ok((r % bound) as usize);
        }
    }
}
mod popup;
const SETS: [&[u8]; 4] = [
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    b"abcdefghijklmnopqrstuvwxyz",
    b"0123456789",
    b"!@#$%^&*",
];
const SEPARATORS: [char; 4] = ['-', ' ', '.', '_'];
#[derive(Clone, Copy)]
struct Settings {
    words: bool,
    classes: [bool; 4],
    min: [usize; 2],
    capitalize: bool,
    number: bool,
    separator: usize,
    avoid_similar: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            words: false,
            classes: [true, true, true, false],
            min: [1, 1],
            capitalize: false,
            number: false,
            separator: 0,
            avoid_similar: false,
        }
    }
}
impl Settings {
    fn make(self, n: usize) -> Result<Zeroizing<String>, &'static str> {
        if self.words {
            self.phrase(n)
        } else {
            self.password(n)
        }
    }
    fn phrase(self, n: usize) -> Result<Zeroizing<String>, &'static str> {
        if !(3..=24).contains(&n) {
            return Err("Choose 3 to 24 words.");
        }
        let list = bip39::Language::English.word_list();
        let mut out = Zeroizing::new(String::with_capacity(n * 10));
        let numbered = if self.number { Some(sample(n)?) } else { None };
        for i in 0..n {
            if i > 0 {
                out.push(SEPARATORS[self.separator])
            }
            let word = list[sample(list.len())?];
            if self.capitalize {
                out.push(word.as_bytes()[0].to_ascii_uppercase() as char);
                out.push_str(&word[1..]);
            } else {
                out.push_str(word)
            }
            if Some(i) == numbered {
                out.push((b'0' + sample(10)? as u8) as char);
            }
        }
        Ok(out)
    }
    fn required(self, n: usize, result: &mut Vec<u8>) -> Result<Vec<u8>, &'static str> {
        let mut alphabet = vec![];

        for (i, set) in SETS.iter().enumerate() {
            if !self.classes[i] {
                continue;
            }
            let allowed: Vec<u8> = set
                .iter()
                .copied()
                .filter(|b| !self.avoid_similar || !b"Il1O0o".contains(b))
                .collect();
            let minimum = [1, 1, self.min[0], self.min[1]][i];
            if minimum > n - result.len() {
                return Err("Reduce the minimums or increase the length.");
            }
            for _ in 0..minimum {
                result.push(allowed[sample(allowed.len())?]);
            }
            alphabet.extend_from_slice(&allowed);
        }
        if alphabet.is_empty() {
            return Err("Include at least one character set.");
        }
        Ok(alphabet)
    }
    fn password(self, n: usize) -> Result<Zeroizing<String>, &'static str> {
        if !(5..=128).contains(&n) {
            return Err("Choose 5 to 128 characters.");
        }
        let mut result = Zeroizing::new(Vec::with_capacity(n));
        let alphabet = self.required(n, &mut result)?;
        while result.len() < n {
            result.push(alphabet[sample(alphabet.len())?]);
        }
        // Randomize all positions, including the required characters.
        for end in (1..n).rev() {
            result.swap(end, sample(end + 1)?);
        }
        Ok(Zeroizing::new(result.iter().map(|&c| c as char).collect()))
    }
}

pub(super) struct Generator {
    config: Settings,
    length: Entity<InputState>,
    value: Result<Zeroizing<String>, &'static str>,
    copied: bool,
    confirm: bool,
}
impl Generator {
    fn refresh(&mut self, cx: &App) {
        let n = self.length.read(cx).value().parse::<usize>().unwrap_or(0);
        self.value = self.config.make(n);
        self.copied = false;
    }
}
impl Dashboard {
    pub(super) fn password_input(&self, cx: &mut Context<Self>) -> Input {
        Input::new(&self.vault.fields[2]).mask_toggle().suffix(
            Button::new("generate-password")
                .small()
                .ghost()
                .icon(IconName::RefreshCw)
                .tooltip("Generate password")
                .on_click(cx.listener(|s, _, w, cx| s.open_generator(w, cx))),
        )
    }
    pub(super) fn open_generator(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let config = Settings::default();
        let length = cx.new(|cx| {
            InputState::new(w, cx)
                .default_value("14")
                .validate(|s, _| s.len() <= 3 && s.bytes().all(|c| c.is_ascii_digit()))
        });
        cx.subscribe(&length, |s, field, event: &input::InputEvent, cx| {
            if matches!(event, input::InputEvent::Change)
                && let Some(g) = &mut s.vault.generator
                && g.length == field
            {
                g.refresh(cx);
                s.touch_vault();
                cx.notify();
            }
        })
        .detach();
        length.update(cx, |i, cx| i.focus(w, cx));
        self.vault.generator = Some(Generator {
            config,
            length,
            value: config.make(14),
            copied: false,
            confirm: !self.vault.editing,
        });
        self.touch_vault();
        cx.notify();
    }
    fn dismiss_generator(&mut self, apply: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.vault.generator.take() else {
            return;
        };
        if apply && let Ok(value) = g.value {
            self.vault.fields[2].update(cx, |i, cx| i.set_value(value.to_string(), w, cx));
            if g.confirm {
                self.vault.fields[3].update(cx, |i, cx| i.set_value(value.to_string(), w, cx));
            }
        }
        self.vault.fields[2].update(cx, |i, cx| i.focus(w, cx));
        self.touch_vault();
        cx.notify();
    }
    fn copy_generated(&mut self, cx: &mut Context<Self>) {
        let Some(g) = &mut self.vault.generator else {
            return;
        };
        let Ok(text) = &g.value else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.vault.copied = Some(ClipboardCopy {
            row: usize::MAX,
            field: CopyField::Password,
            started: Instant::now(),
            timeout: Duration::from_secs(30),
            text: text.clone(),
        });
        g.copied = true;
        self.touch_vault();
        cx.notify();
    }
    fn configure(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        if let Some(g) = &mut self.vault.generator {
            change(&mut g.config);
            g.refresh(cx);
            self.touch_vault();
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;
    #[test]
    fn bounds_classes_and_minima() {
        let mut cfg = Settings::default();
        assert!(cfg.make(4).is_err() && cfg.make(129).is_err());
        cfg.classes = [false; 4];
        assert!(cfg.make(14).is_err());
        cfg.classes = [true; 4];
        cfg.min = [2, 3];
        cfg.avoid_similar = true;
        assert!(cfg.make(6).is_err());
        for n in [7, 14, 128] {
            let out = cfg.make(n).unwrap();
            assert_eq!(out.len(), n);
            assert!(!out.bytes().any(|b| b"Il1O0o".contains(&b)));
            assert!(out.bytes().filter(u8::is_ascii_digit).count() >= 2);
            assert!(out.bytes().filter(u8::is_ascii_punctuation).count() >= 3);
        }
        cfg.classes = [false, false, true, false];
        assert!(cfg.make(5).unwrap().bytes().all(|b| b.is_ascii_digit()));
    }
    #[test]
    fn passphrase_options() {
        let cfg = Settings {
            words: true,
            capitalize: true,
            number: true,
            separator: 2,
            ..Default::default()
        };
        let out = cfg.make(8).unwrap();
        assert!(
            out.split('.').count() == 8
                && out.split('.').all(|w| w.as_bytes()[0].is_ascii_uppercase())
        );
        assert!(out.bytes().filter(u8::is_ascii_digit).count() == 1);
        assert!(cfg.make(2).is_err() && cfg.make(25).is_err());
    }
}
