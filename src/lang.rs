//! Which language to use, and the few sentences that are built outside the window.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Pl,
}

impl Lang {
    /// `setting` is "auto", "en" or "pl".
    pub fn new(setting: &str) -> Self {
        let system = || {
            ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
                .unwrap_or_default()
        };
        let code = if setting == "auto" {
            system()
        } else {
            setting.to_owned()
        };
        if code.starts_with("pl") {
            Lang::Pl
        } else {
            Lang::En
        }
    }

    /// For Slint's bundled translations; English is the source text.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "",
            Lang::Pl => "pl",
        }
    }

    pub fn charge_me(self) -> &'static str {
        match self {
            Lang::En => "Charge your mouse",
            Lang::Pl => "Podładuj myszkę",
        }
    }

    pub fn battery_left(self, model: &str, percent: u8) -> String {
        match self {
            Lang::En => format!("{model} has {percent}% left"),
            Lang::Pl => format!("{model} ma jeszcze {percent}% baterii"),
        }
    }

    /// Two significant units at most: "11 days", "9 h", "40 min".
    pub fn duration(self, minutes: u64) -> String {
        let (days, hours) = (minutes / 1440, minutes / 60);
        match self {
            Lang::En if days >= 2 => format!("{days} days"),
            Lang::Pl if days >= 2 => format!("{days} dni"),
            _ if hours >= 1 => format!("{hours} h"),
            _ => format!("{} min", minutes.max(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Lang;

    #[test]
    fn durations() {
        assert_eq!(Lang::Pl.duration(11 * 1440), "11 dni");
        assert_eq!(Lang::En.duration(47 * 60), "47 h");
        assert_eq!(Lang::En.duration(0), "1 min");
    }

    /// Every `@tr` in the interface has a Polish text, and no Polish text is left over.
    #[test]
    fn polish_is_complete() {
        let mut used = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir("ui").unwrap().flatten() {
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            for part in text.split("@tr(\"").skip(1) {
                let end = part.find("\"").unwrap();
                used.insert(part[..end].to_owned());
            }
        }
        let po = std::fs::read_to_string("lang/pl/LC_MESSAGES/gryzon.po").unwrap();
        let mut have = std::collections::BTreeSet::new();
        for block in po.split("\n\n").skip(1) {
            let field = |k: &str| {
                block
                    .lines()
                    .find_map(|l| l.strip_prefix(k)?.strip_suffix('"').map(str::to_owned))
            };
            let (Some(id), Some(text)) = (field("msgid \""), field("msgstr \"")) else {
                continue;
            };
            assert!(!text.is_empty(), "empty: {id}");
            assert!(have.insert(id.clone()), "twice: {id}");
        }
        let missing: Vec<_> = used.difference(&have).collect();
        let stale: Vec<_> = have.difference(&used).collect();
        assert!(
            missing.is_empty() && stale.is_empty(),
            "missing {missing:#?} stale {stale:#?}"
        );
    }
}
