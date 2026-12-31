/// Minúscula e sem acento (á → a, Ç → c, ß → ss...).
pub(crate) fn fold_char(c: char) -> impl Iterator<Item = char> {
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
