// A small backtracking matcher for the few JS regular expressions rxo reads
// screens and git output with (no regex crate): the same greedy,
// leftmost-first semantics, built from nodes instead of parsed.
pub type Class = fn(char) -> bool;

pub enum Node {
    Lit(char),
    Class(Class),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    /// Greedy repeat, min..=max.
    Rep(Box<Node>, usize, usize),
    Group(usize, Box<Node>),
    /// (?!x) for one character class (the end of the text passes).
    NotAhead(Class),
    /// (?<!x) for one character class (the start of the text passes).
    NotBehind(Class),
    /// \b
    WordBoundary,
}

pub fn lit(s: &str) -> Node {
    Node::Seq(s.chars().map(Node::Lit).collect())
}
pub fn rep(n: Node, min: usize, max: usize) -> Node {
    Node::Rep(Box::new(n), min, max)
}
pub fn opt(n: Node) -> Node {
    rep(n, 0, 1)
}
pub fn star(n: Node) -> Node {
    rep(n, 0, usize::MAX)
}
pub fn plus(n: Node) -> Node {
    rep(n, 1, usize::MAX)
}
pub fn group(i: usize, n: Node) -> Node {
    Node::Group(i, Box::new(n))
}

pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
pub fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

type Caps = Vec<Option<(usize, usize)>>;

// The nodes compile to a small program run with an explicit backtrack stack
// on the heap, so a long line can't overflow the call stack (panic=abort
// would kill the palette).
#[derive(Clone, Copy)]
enum Inst {
    Lit(char),
    Class(Class),
    /// Try the first, then (on failure) the second.
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    NotAhead(Class),
    NotBehind(Class),
    WordBoundary,
    Match,
}

enum Back {
    Branch(usize, usize),
    Restore(usize, Option<usize>),
}

/// Whether n can match without consuming a character.
fn nullable(n: &Node) -> bool {
    match n {
        Node::Lit(_) | Node::Class(_) => false,
        Node::Seq(ns) => ns.iter().all(nullable),
        Node::Alt(ns) => ns.iter().any(nullable),
        Node::Rep(x, min, _) => *min == 0 || nullable(x),
        Node::Group(_, x) => nullable(x),
        Node::NotAhead(_) | Node::NotBehind(_) | Node::WordBoundary => true,
    }
}

fn compile(n: &Node, p: &mut Vec<Inst>) {
    match n {
        Node::Lit(c) => p.push(Inst::Lit(*c)),
        Node::Class(f) => p.push(Inst::Class(*f)),
        Node::Seq(ns) => ns.iter().for_each(|x| compile(x, p)),
        Node::Alt(ns) => {
            let mut jumps = Vec::new();
            for (k, x) in ns.iter().enumerate() {
                if k + 1 < ns.len() {
                    let split = p.len();
                    p.push(Inst::Split(split + 1, 0));
                    compile(x, p);
                    jumps.push(p.len());
                    p.push(Inst::Jmp(0));
                    let next = p.len();
                    p[split] = Inst::Split(split + 1, next);
                } else {
                    compile(x, p);
                }
            }
            let end = p.len();
            for j in jumps {
                p[j] = Inst::Jmp(end);
            }
        }
        Node::Rep(x, min, max) => {
            for _ in 0..*min {
                compile(x, p);
            }
            // An unbounded repeat of something that can match empty would
            // loop; none of ours does, but cap it at one more just in case.
            let max = if *max == usize::MAX && nullable(x) { min + 1 } else { *max };
            if max == usize::MAX {
                let top = p.len();
                p.push(Inst::Split(top + 1, 0));
                compile(x, p);
                p.push(Inst::Jmp(top));
                let end = p.len();
                p[top] = Inst::Split(top + 1, end);
            } else {
                let mut splits = Vec::new();
                for _ in *min..max {
                    splits.push(p.len());
                    p.push(Inst::Split(0, 0));
                    compile(x, p);
                }
                let end = p.len();
                for sp in splits {
                    p[sp] = Inst::Split(sp + 1, end);
                }
            }
        }
        Node::Group(g, x) => {
            p.push(Inst::Save(2 * g));
            compile(x, p);
            p.push(Inst::Save(2 * g + 1));
        }
        Node::NotAhead(f) => p.push(Inst::NotAhead(*f)),
        Node::NotBehind(f) => p.push(Inst::NotBehind(*f)),
        Node::WordBoundary => p.push(Inst::WordBoundary),
    }
}

pub struct Re {
    prog: Vec<Inst>,
    groups: usize,
}

pub struct Match {
    pub start: usize,
    pub end: usize,
    caps: Caps,
}

impl Match {
    /// Group i's text (by char positions in s), if it took part.
    pub fn get(&self, s: &[char], i: usize) -> Option<String> {
        self.caps.get(i).copied().flatten().map(|(a, b)| s[a..b].iter().collect())
    }
}

impl Re {
    pub fn new(root: Node, groups: usize) -> Re {
        let mut prog = Vec::new();
        compile(&root, &mut prog);
        prog.push(Inst::Match);
        Re { prog, groups }
    }

    /// The match starting at i, if any. Err when the step budget runs out.
    fn at(&self, s: &[char], start: usize, budget: &mut usize) -> Result<Option<Match>, ()> {
        let mut slots: Vec<Option<usize>> = vec![None; 2 * (self.groups + 1)];
        let mut stack: Vec<Back> = Vec::new();
        let (mut pc, mut i) = (0, start);
        loop {
            if *budget == 0 {
                return Err(());
            }
            *budget -= 1;
            let ok = match self.prog[pc] {
                Inst::Lit(ch) => {
                    i < s.len() && s[i] == ch && {
                        i += 1;
                        true
                    }
                }
                Inst::Class(f) => {
                    i < s.len() && f(s[i]) && {
                        i += 1;
                        true
                    }
                }
                Inst::Split(a, b) => {
                    stack.push(Back::Branch(b, i));
                    pc = a;
                    continue;
                }
                Inst::Jmp(a) => {
                    pc = a;
                    continue;
                }
                Inst::Save(k) => {
                    stack.push(Back::Restore(k, slots[k]));
                    slots[k] = Some(i);
                    true
                }
                Inst::NotAhead(f) => !(i < s.len() && f(s[i])),
                Inst::NotBehind(f) => !(i > 0 && f(s[i - 1])),
                Inst::WordBoundary => (i > 0 && is_word(s[i - 1])) != (i < s.len() && is_word(s[i])),
                Inst::Match => {
                    let mut caps: Caps = (0..=self.groups).map(|g| slots[2 * g].zip(slots[2 * g + 1])).collect();
                    caps[0] = Some((start, i));
                    return Ok(Some(Match { start, end: i, caps }));
                }
            };
            if ok {
                pc += 1;
                continue;
            }
            loop {
                match stack.pop() {
                    None => return Ok(None),
                    Some(Back::Restore(k, v)) => slots[k] = v,
                    Some(Back::Branch(p, j)) => {
                        pc = p;
                        i = j;
                        break;
                    }
                }
            }
        }
    }

    /// Every match, as JS's global flag finds them (leftmost first, the next
    /// search from where the last match ended).
    ///
    /// Backtracking can take quadratic time on a hostile line, so a pass has a
    /// step budget in proportion to the text; past it, the matches so far.
    pub fn find_all(&self, s: &[char]) -> Vec<Match> {
        let mut budget = 100_000 + 64 * s.len();
        let mut out = Vec::new();
        let mut i = 0;
        while i <= s.len() {
            match self.at(s, i, &mut budget) {
                Ok(Some(m)) => {
                    i = if m.end == m.start { m.end + 1 } else { m.end };
                    out.push(m);
                }
                Ok(None) => i += 1,
                Err(()) => break,
            }
        }
        out
    }

    /// s.replace(re (global), f(match)).
    pub fn replace_all(&self, s: &[char], mut f: impl FnMut(&Match) -> String) -> Vec<char> {
        let mut out = Vec::with_capacity(s.len());
        let mut last = 0;
        for m in self.find_all(s) {
            out.extend_from_slice(&s[last..m.start]);
            out.extend(f(&m).chars());
            last = m.end;
        }
        out.extend_from_slice(&s[last..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(re: &Re, s: &str) -> Vec<String> {
        let c: Vec<char> = s.chars().collect();
        re.find_all(&c).iter().map(|m| c[m.start..m.end].iter().collect()).collect()
    }

    #[test]
    fn greedy_with_backtracking_alternation_and_bounded_repeats() {
        // \w+\.\w  : the greedy run gives back what the dot needs.
        let re = Re::new(Node::Seq(vec![plus(Node::Class(is_word)), Node::Lit('.'), Node::Class(is_word)]), 0);
        assert_eq!(all(&re, "ab.cd ef.g"), vec!["ab.c", "ef.g"]);
        // (?:ab|a)c, leftmost-first
        let re = Re::new(Node::Seq(vec![Node::Alt(vec![lit("ab"), lit("a")]), Node::Lit('c')]), 0);
        assert_eq!(all(&re, "abc ac"), vec!["abc", "ac"]);
        // x{1,2}y
        let re = Re::new(Node::Seq(vec![rep(Node::Lit('x'), 1, 2), Node::Lit('y')]), 0);
        assert_eq!(all(&re, "xxxy xy y"), vec!["xxy", "xy"]);
    }

    #[test]
    fn groups_lookarounds_and_word_boundaries() {
        // (?<!\w)(\d+)(?:-(\d+))?(?!\w)
        let re = Re::new(
            Node::Seq(vec![
                Node::NotBehind(is_word),
                group(1, plus(Node::Class(is_digit))),
                opt(Node::Seq(vec![Node::Lit('-'), group(2, plus(Node::Class(is_digit)))])),
                Node::NotAhead(is_word),
            ]),
            2,
        );
        let c: Vec<char> = "12-34 a5 6".chars().collect();
        let ms = re.find_all(&c);
        assert_eq!(ms.len(), 2);
        assert_eq!((ms[0].get(&c, 1), ms[0].get(&c, 2)), (Some("12".into()), Some("34".into())));
        assert_eq!((ms[1].get(&c, 1), ms[1].get(&c, 2)), (Some("6".into()), None));
        let re = Re::new(Node::Seq(vec![Node::WordBoundary, lit("on")]), 0);
        assert_eq!(all(&re, "on con on"), vec!["on", "on"]);
    }

    #[test]
    fn a_long_match_doesnt_use_the_call_stack() {
        let re = Re::new(Node::Seq(vec![lit("://"), plus(Node::Class(|c| c != ' '))]), 0);
        let s = format!("x://{} y", "a".repeat(1_000_000));
        assert_eq!(all(&re, &s)[0].len(), 1_000_003);
    }
}
