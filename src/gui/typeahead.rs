//! Busca por digitação na lista de arquivos, no estilo do Explorador do Windows.
//!
//! Digitar uma letra ou uma sequência rápida posiciona no primeiro item cujo nome começa com ela.
//! Após uma pausa (`RESET`) a sequência recomeça. Repetir a mesma letra ("aaa") percorre os itens
//! que começam com ela. A comparação ignora maiúsculas e acentos.
use std::time::{Duration, Instant};

/// Pausa que encerra a sequência digitada (o Windows usa cerca de 1 s).
pub const RESET: Duration = Duration::from_millis(1000);

#[derive(Default)]
pub struct TypeAhead {
    buffer: String,
    last: Option<Instant>,
}

impl TypeAhead {
    /// Acrescenta o texto digitado e devolve a linha onde posicionar, se houver.
    /// `cursor` é a linha atual; `name(row)` dá o nome exibido em cada linha.
    pub fn push<'a>(
        &mut self,
        text: &str,
        now: Instant,
        rows: usize,
        cursor: Option<usize>,
        name: impl Fn(usize) -> &'a str,
    ) -> Option<usize> {
        if self.last.is_none_or(|t| now.duration_since(t) > RESET) {
            self.buffer.clear();
        }
        self.last = Some(now);
        for c in text.chars().filter(|c| !c.is_control()) {
            // Espaço só conta no meio de uma sequência (nomes com espaço).
            if c == ' ' && self.buffer.is_empty() {
                continue;
            }
            self.buffer.extend(fold_char(c));
        }
        if self.buffer.is_empty() || rows == 0 {
            return None;
        }
        find(&self.buffer, rows, cursor, name)
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
        self.last = None;
    }

    pub fn is_active(&self, now: Instant) -> bool {
        !self.buffer.is_empty() && self.last.is_some_and(|t| now.duration_since(t) <= RESET)
    }
}

/// Procura a linha para a sequência `buffer` (já normalizada).
fn find<'a>(buffer: &str, rows: usize, cursor: Option<usize>, name: impl Fn(usize) -> &'a str) -> Option<usize> {
    let mut chars = buffer.chars();
    let first = chars.next()?;
    let repeated = buffer.chars().count() > 1 && chars.all(|c| c == first);
    // Uma letra só, ou a mesma letra repetida: vai para o PRÓXIMO item com essa inicial.
    // Sequência de letras diferentes: mantém o item atual se ele ainda combina.
    let (prefix, skip_current): (String, bool) = if repeated {
        (first.to_string(), true)
    } else {
        (buffer.to_string(), buffer.chars().count() == 1)
    };
    let start = match cursor {
        Some(c) if c < rows => {
            if skip_current {
                c + 1
            } else {
                c
            }
        }
        _ => 0,
    };
    (0..rows)
        .map(|k| (start + k) % rows)
        .find(|&row| starts_with_folded(name(row), &prefix))
}

fn starts_with_folded(name: &str, prefix: &str) -> bool {
    let mut it = name.chars().flat_map(fold_char);
    prefix.chars().all(|p| it.next() == Some(p))
}

/// Minúscula e sem acento (á → a, Ç → c, ß → ss...).
fn fold_char(c: char) -> impl Iterator<Item = char> {
    let base = match c {
        'À'..='Å' | 'à'..='å' | 'Ā' | 'ā' | 'Ă' | 'ă' | 'Ą' | 'ą' => 'a',
        'Ç' | 'ç' | 'Ć' | 'ć' | 'Č' | 'č' => 'c',
        'È'..='Ë' | 'è'..='ë' | 'Ē' | 'ē' | 'Ę' | 'ę' | 'Ě' | 'ě' => 'e',
        'Ì'..='Ï' | 'ì'..='ï' | 'Ī' | 'ī' => 'i',
        'Ñ' | 'ñ' | 'Ń' | 'ń' | 'Ň' | 'ň' => 'n',
        'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' | 'Ō' | 'ō' | 'Ő' | 'ő' => 'o',
        'Ù'..='Ü' | 'ù'..='ü' | 'Ū' | 'ū' | 'Ů' | 'ů' | 'Ű' | 'ű' => 'u',
        'Ý' | 'ý' | 'ÿ' | 'Ÿ' => 'y',
        'Š' | 'š' | 'Ś' | 'ś' => 's',
        'Ž' | 'ž' | 'Ź' | 'ź' | 'Ż' | 'ż' => 'z',
        'ß' => return Fold::Two('s', 's'),
        _ => return Fold::from_lower(c),
    };
    Fold::One(base)
}

enum Fold {
    None,
    One(char),
    Two(char, char),
}

impl Fold {
    fn from_lower(c: char) -> Fold {
        let mut l = c.to_lowercase();
        match (l.next(), l.next()) {
            (Some(a), None) => Fold::One(a),
            (Some(a), Some(b)) => Fold::Two(a, b),
            _ => Fold::None,
        }
    }
}

impl Iterator for Fold {
    type Item = char;
    fn next(&mut self) -> Option<char> {
        match std::mem::replace(self, Fold::None) {
            Fold::None => None,
            Fold::One(a) => Some(a),
            Fold::Two(a, b) => {
                *self = Fold::One(b);
                Some(a)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = ["assets", "Área de trabalho", "build.rs", "Cargo.lock", "Cargo.toml", "çedilha"];

    fn typed(ta: &mut TypeAhead, s: &str, t: Instant, cursor: Option<usize>) -> Option<usize> {
        ta.push(s, t, NAMES.len(), cursor, |r| NAMES[r])
    }

    #[test]
    fn sequencia_rapida_posiciona_pelo_prefixo() {
        let mut ta = TypeAhead::default();
        let t = Instant::now();
        assert_eq!(typed(&mut ta, "c", t, None), Some(3));
        assert_eq!(typed(&mut ta, "a", t, Some(3)), Some(3));
        assert_eq!(typed(&mut ta, "rgo.t", t, Some(3)), Some(4));
    }

    #[test]
    fn ignora_maiusculas_e_acentos() {
        let mut ta = TypeAhead::default();
        let t = Instant::now();
        assert_eq!(typed(&mut ta, "AR", t, None), Some(1));
        ta.reset();
        assert_eq!(typed(&mut ta, "c", t, Some(4)), Some(5)); // ç conta como c
    }

    #[test]
    fn repetir_a_letra_percorre_os_itens() {
        let mut ta = TypeAhead::default();
        let t = Instant::now();
        assert_eq!(typed(&mut ta, "a", t, None), Some(0));
        assert_eq!(typed(&mut ta, "a", t, Some(0)), Some(1));
        assert_eq!(typed(&mut ta, "a", t, Some(1)), Some(0)); // volta ao início
    }

    #[test]
    fn pausa_recomeca_a_sequencia() {
        let mut ta = TypeAhead::default();
        let t = Instant::now();
        assert_eq!(typed(&mut ta, "c", t, None), Some(3));
        assert_eq!(typed(&mut ta, "b", t + RESET + Duration::from_millis(50), Some(3)), Some(2));
    }

    #[test]
    fn sem_correspondencia_nao_move() {
        let mut ta = TypeAhead::default();
        assert_eq!(typed(&mut ta, "x", Instant::now(), Some(2)), None);
    }
}
