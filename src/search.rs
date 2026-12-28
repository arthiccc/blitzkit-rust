//! Tank name search: ignores spaces, dashes, dots and accents, puts the
//! closest names first and lets a typo through.

/// "Škoda T 56" -> "skodat56"
fn squash(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).map(plain).filter(|c| c.is_alphanumeric()).collect()
}

fn plain(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ą' => 'a',
        'č' | 'ć' | 'ç' => 'c',
        'ď' => 'd',
        'é' | 'è' | 'ê' | 'ë' | 'ě' | 'ę' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ł' => 'l',
        'ň' | 'ń' | 'ñ' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
        'ř' => 'r',
        'š' | 'ś' => 's',
        'ť' => 't',
        'ú' | 'ù' | 'û' | 'ü' | 'ů' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        c => c,
    }
}

/// How well `name` (or the file name `key`) fits the query: lower is better,
/// None is no match. 5 and up are typo guesses.
pub fn score(query: &str, name: &str, key: &str) -> Option<u32> {
    let q = squash(query);
    if q.is_empty() {
        return Some(0);
    }
    let n = squash(name);
    if n == q {
        return Some(0);
    }
    if n.starts_with(&q) {
        return Some(1);
    }
    // from the start of a later word: "lewan" in "60TP Lewandowskiego"
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if (1..words.len()).any(|i| squash(&words[i..].concat()).starts_with(&q)) {
        return Some(2);
    }
    if n.contains(&q) {
        return Some(3);
    }
    // every typed word somewhere in the name, in any order: "120 amx"
    let parts: Vec<String> = query.split_whitespace().map(squash).filter(|p| !p.is_empty()).collect();
    if squash(key).contains(&q) || (parts.len() > 1 && parts.iter().all(|p| n.contains(p.as_str()))) {
        return Some(4);
    }
    // Typos: only for longer words, and digits must be right, since "e100" and
    // "e50" are different tanks rather than a slip.
    let len = q.chars().count();
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    // short forms: "jge100" for "Jagdpanzer E 100", letters in order from the first one
    if len >= 4 && digits(&n) == digits(&q) && n.chars().next() == q.chars().next() {
        let mut rest = n.chars();
        if q.chars().all(|c| rest.any(|x| x == c)) {
            return Some(5);
        }
    }
    let letters = q.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 4 || !digits(&n).contains(&digits(&q)) {
        return None;
    }
    let allowed = if len >= 8 { 2 } else { 1 };
    let d = distance(&q, &n);
    (d <= allowed).then_some(4 + d)
}

/// The same, but words can also be one of its labels: "animated", or "special moon".
/// Names come first, then labels, then typo guesses.
pub fn labeled(query: &str, name: &str, key: &str, labels: &[&str]) -> Option<u32> {
    let by_name = score(query, name, key);
    // 0 for a label, 1 for one with a typo
    let is_label = |word: &str| -> Option<u32> {
        let q = squash(word);
        let len = q.chars().count();
        let fits = |l: &&str| -> Option<u32> {
            if len >= 3 && l.starts_with(&q) {
                return Some(0);
            }
            let close = len >= 5 && len.abs_diff(l.chars().count()) <= 2 && l.chars().next() == q.chars().next();
            (close && distance(&q, l) <= if len >= 8 { 2 } else { 1 }).then_some(1)
        };
        labels.iter().filter_map(fits).min()
    };
    let (mut typos, mut labels, mut rest) = (0, 0, vec![]);
    for word in query.split_whitespace() {
        match is_label(word) {
            Some(t) => (typos, labels) = (typos + t, labels + 1),
            None => rest.push(word),
        }
    }
    let by_label = if labels == 0 { None } else { score(&rest.join(" "), name, key).map(|s| 4 + typos + s) };
    by_name.into_iter().chain(by_label).min()
}

/// Fewest edits that turn `q` into some stretch of `n`. A swapped pair counts as one.
fn distance(q: &str, n: &str) -> u32 {
    let (q, n): (Vec<char>, Vec<char>) = (q.chars().collect(), n.chars().collect());
    let mut before = vec![];
    let mut prev = vec![0u32; n.len() + 1]; // the stretch may start anywhere
    for i in 1..=q.len() {
        let mut cur = vec![i as u32; n.len() + 1];
        for j in 1..=n.len() {
            let same = (q[i - 1] != n[j - 1]) as u32;
            cur[j] = (prev[j - 1] + same).min(prev[j] + 1).min(cur[j - 1] + 1);
            if i > 1 && j > 1 && q[i - 1] == n[j - 2] && q[i - 2] == n[j - 1] {
                let swap: &Vec<u32> = &before;
                cur[j] = cur[j].min(swap[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut prev, cur);
    }
    prev.into_iter().min().unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TANKS: [&str; 16] = [
        "E 100", "Jg.Pz. E 100", "E 50 M", "E 75", "60TP Lewandowskiego", "AMX 50 120", "AMX 50 B", "Kranvagn",
        "Škoda T 56", "T-100 LT", "T-62A", "Obj. 140", "IS-7", "XM551 Sheridan", "Bat.-Châtillon 25 t", "WZ-113",
    ];

    fn find(q: &str) -> Vec<&'static str> {
        let mut v: Vec<(u32, &str)> = TANKS.iter().filter_map(|t| Some((score(q, t, "")?, *t))).collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }

    #[test]
    fn finds_what_people_type() {
        assert_eq!(find("e100"), ["E 100", "Jg.Pz. E 100"]);
        assert_eq!(find("E-100")[0], "E 100");
        assert_eq!(find("jge100"), ["Jg.Pz. E 100"]);
        assert_eq!(score("jge100", "Jagdpanzer E 100", ""), Some(5));
        assert_eq!(find("jgpze100"), ["Jg.Pz. E 100"]);
        assert_eq!(find("jg e100"), ["Jg.Pz. E 100"]);
        assert_eq!(find("is7"), ["IS-7"]);
        assert_eq!(find("t62a"), ["T-62A"]);
        assert_eq!(find("obj140"), ["Obj. 140"]);
        assert_eq!(find("skoda"), ["Škoda T 56"]);
        assert_eq!(find("chatillon"), ["Bat.-Châtillon 25 t"]);
        assert_eq!(find("lewan"), ["60TP Lewandowskiego"]);
        assert_eq!(find("120 amx"), ["AMX 50 120"]);
    }

    #[test]
    fn labels() {
        let camos: [(&str, &[&str]); 4] = [
            ("Animal Instinct", &["special"]),
            ("Moon Palace", &["special", "animated", "animation"]),
            ("Spirit of the Moon", &["improved"]),
            ("Tanky the Snowman", &["legendary", "attachments"]),
        ];
        let find = |q: &str| {
            let mut v: Vec<_> = camos.iter().filter_map(|c| Some((labeled(q, c.0, "", c.1)?, c.0))).collect();
            v.sort_by_key(|x| x.0);
            v.into_iter().map(|x| x.1).collect::<Vec<_>>()
        };
        for q in ["animated", "Animated", "animted", "animatde", "aniamted", "animation"] {
            // a typo guess may follow
            assert_eq!(find(q)[0], "Moon Palace", "{q}");
        }
        // names first
        assert_eq!(find("anim"), ["Animal Instinct", "Moon Palace"]);
        assert_eq!(find("animated moon"), ["Moon Palace"]);
        assert_eq!(find("moon special"), ["Moon Palace"]);
        assert_eq!(find("moon"), ["Moon Palace", "Spirit of the Moon"]);
        assert_eq!(find("attachment"), ["Tanky the Snowman"]);
        assert_eq!(find("animated snowman"), [""; 0]);
    }

    #[test]
    fn forgives_typos_but_not_numbers() {
        assert_eq!(find("sheriden"), ["XM551 Sheridan"]);
        assert_eq!(find("kravnagn"), ["Kranvagn"]);
        assert_eq!(find("krnvagn"), ["Kranvagn"]);
        assert_eq!(find("e 75"), ["E 75"]);
        assert!(find("e90").is_empty());
        assert!(find("zzzzzz").is_empty());
    }
}
