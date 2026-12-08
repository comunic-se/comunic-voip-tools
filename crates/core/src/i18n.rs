//! Idioma das mensagens do motor (achados, erros, alertas): português, inglês ou chinês.
//!
//! O texto em português continua no código, ao lado das traduções:
//!
//! ```
//! use comunic_core::{tr, trf};
//! let titulo: &str = tr!("Sem rede", "No network", "无网络");
//! let n = 3;
//! let detalhe: String = trf!("{n} saltos", "{n} hops", "{n} 跳");
//! ```
//!
//! O app escolhe o idioma ao abrir ([`set_lang`]) e quando o técnico troca na interface.
//! A linha de comando fica em português.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// Idiomas suportados.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Pt,
    En,
    Zh,
}

impl Lang {
    /// Código usado pela interface e pelo instalador: `pt-BR`, `en`, `zh-CN`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Pt => "pt-BR",
            Lang::En => "en",
            Lang::Zh => "zh-CN",
        }
    }

    /// Aceita `pt-BR`, `pt`, `en-US`, `zh-CN`, `zh_Hans`… (sem diferenciar maiúsculas).
    pub fn parse(s: &str) -> Option<Lang> {
        let s = s.trim().to_ascii_lowercase();
        if s.starts_with("pt") {
            Some(Lang::Pt)
        } else if s.starts_with("en") {
            Some(Lang::En)
        } else if s.starts_with("zh") {
            Some(Lang::Zh)
        } else {
            None
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static THIS_THREAD: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// Idioma atual das mensagens.
pub fn lang() -> Lang {
    if let Some(l) = THIS_THREAD.with(Cell::get) {
        return l;
    }
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Zh,
        _ => Lang::Pt,
    }
}

/// Troca o idioma das mensagens geradas daqui em diante.
pub fn set_lang(l: Lang) {
    LANG.store(
        match l {
            Lang::Pt => 0,
            Lang::En => 1,
            Lang::Zh => 2,
        },
        Ordering::Relaxed,
    );
}

/// Roda `f` com outro idioma só nesta thread (testes, relatórios num idioma fixo).
pub fn with_lang<R>(l: Lang, f: impl FnOnce() -> R) -> R {
    let old = THIS_THREAD.with(|c| c.replace(Some(l)));
    let r = f();
    THIS_THREAD.with(|c| c.set(old));
    r
}

/// Frase fixa no idioma atual: `tr!("pt", "en", "zh")` → `&'static str`.
#[macro_export]
macro_rules! tr {
    ($pt:literal, $en:literal, $zh:literal $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::Pt => $pt,
            $crate::i18n::Lang::En => $en,
            $crate::i18n::Lang::Zh => $zh,
        }
    };
}

/// Frase com valores no idioma atual, como `format!`: `trf!("pt {x}", "en {x}", "zh {x}")` → `String`.
#[macro_export]
macro_rules! trf {
    ($pt:literal, $en:literal, $zh:literal $(, $arg:expr)* $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::Pt => format!($pt $(, $arg)*),
            $crate::i18n::Lang::En => format!($en $(, $arg)*),
            $crate::i18n::Lang::Zh => format!($zh $(, $arg)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn troca_idioma() {
        // with_lang: não mexe no idioma global (os outros testes rodam em paralelo)
        let n = 2;
        with_lang(Lang::En, || {
            assert_eq!(tr!("Sim", "Yes", "是"), "Yes");
            assert_eq!(trf!("{n} saltos", "{n} hops", "{n} 跳"), "2 hops");
            assert_eq!(trf!("{} de {}", "{} of {}", "{1} 中的 {0}", 1, 3), "1 of 3");
        });
        with_lang(Lang::Zh, || assert_eq!(trf!("{} de {}", "{} of {}", "{1} 中的 {0}", 1, 3), "3 中的 1"));
        assert_eq!(tr!("Sim", "Yes", "是"), "Sim");
        assert_eq!(Lang::parse("zh_Hans"), Some(Lang::Zh));
        assert_eq!(Lang::parse("PT-br"), Some(Lang::Pt));
        assert_eq!(Lang::parse("fr"), None);
    }
}
