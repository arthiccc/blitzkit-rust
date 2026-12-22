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
    fn forgives_typos_but_not_numbers() {
        assert_eq!(find("sheriden"), ["XM551 Sheridan"]);
        assert_eq!(find("kravnagn"), ["Kranvagn"]);
        assert_eq!(find("krnvagn"), ["Kranvagn"]);
        assert_eq!(find("e 75"), ["E 75"]);
        assert!(find("e90").is_empty());
        assert!(find("zzzzzz").is_empty());
    }
}
