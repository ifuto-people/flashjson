

#[derive(Clone, Debug)]
struct Inst {
    op: Op,
    a: u16,
    b: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Char,
    Any,
    Class,
    Nclass,
    Digit,
    Ndigit,
    Word,
    Nword,
    Space,
    Nspace,
    Split,
    Jump,
    Bol,
    Eol,
    Match,
}

#[derive(Clone, Debug)]
struct Class {
    ranges: Vec<(char, char)>,
}

pub struct Regex {
    inst: Vec<Inst>,
    classes: Vec<Class>,
    start: usize,
}

#[derive(Debug)]
pub struct ReError;

struct Comp<'a> {
    src: Vec<char>,
    i: usize,
    inst: Vec<Inst>,
    classes: Vec<Class>,
    err: bool,
    _life: std::marker::PhantomData<&'a ()>,
}

#[derive(Clone)]
struct Frag {
    start: usize,
    outs: Vec<(usize, u8)>,
}

impl Regex {
    pub fn compile(pat: &str) -> Result<Self, ReError> {
        let mut c = Comp {
            src: pat.chars().collect(),
            i: 0,
            inst: Vec::new(),
            classes: Vec::new(),
            err: false,
            _life: std::marker::PhantomData,
        };
        let frag = c.expr()?;
        let end = c.emit(Op::Match, 0, 0);
        c.patch(&frag.outs, end);
        if c.err || c.inst.len() > 1024 {
            return Err(ReError);
        }
        Ok(Regex {
            start: frag.start,
            inst: c.inst,
            classes: c.classes,
        })
    }

    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let n = self.inst.len();
        let mut stamp = vec![0u32; n];
        let mut epoch = 1u32;
        let mut cur = Vec::new();
        let mut next = Vec::new();
        self.closure(self.start, 0, chars.len(), &mut cur, &mut stamp, epoch);
        if cur.iter().any(|&pc| self.inst[pc].op == Op::Match) {
            return true;
        }
        for (pos, &ch) in chars.iter().enumerate() {
            epoch = epoch.wrapping_add(1);
            if epoch == 0 {
                stamp.fill(0);
                epoch = 1;
            }
            next.clear();
            for &pc in &cur {
                let inst = &self.inst[pc];
                if self.takes(inst, ch) {
                    let nxt = inst.a as usize;
                    self.closure(nxt, pos + 1, chars.len(), &mut next, &mut stamp, epoch);
                }
            }

            self.closure(self.start, pos + 1, chars.len(), &mut next, &mut stamp, epoch);
            std::mem::swap(&mut cur, &mut next);
            if cur.iter().any(|&pc| self.inst[pc].op == Op::Match) {
                return true;
            }
        }
        false
    }

    fn takes(&self, inst: &Inst, ch: char) -> bool {
        match inst.op {
            Op::Char => char::from_u32(u32::from(inst.b)).unwrap_or('\0') == ch,
            Op::Any => ch != '\n',
            Op::Class => self.classes[inst.b as usize].has(ch),
            Op::Nclass => !self.classes[inst.b as usize].has(ch),
            Op::Digit => ch.is_ascii_digit(),
            Op::Ndigit => !ch.is_ascii_digit(),
            Op::Word => ch.is_ascii_alphanumeric() || ch == '_',
            Op::Nword => !(ch.is_ascii_alphanumeric() || ch == '_'),
            Op::Space => ch.is_whitespace(),
            Op::Nspace => !ch.is_whitespace(),
            _ => false,
        }
    }

    fn closure(
        &self,
        pc: usize,
        pos: usize,
        len: usize,
        out: &mut Vec<usize>,
        stamp: &mut [u32],
        epoch: u32,
    ) {
        let mut stack = vec![pc];
        while let Some(pc) = stack.pop() {
            if pc >= self.inst.len() || stamp[pc] == epoch {
                continue;
            }
            stamp[pc] = epoch;
            let inst = &self.inst[pc];
            match inst.op {
                Op::Split => {
                    stack.push(inst.a as usize);
                    stack.push(inst.b as usize);
                }
                Op::Jump | Op::Bol | Op::Eol => {
                    let ok = match inst.op {
                        Op::Bol => pos == 0,
                        Op::Eol => pos == len,
                        _ => true,
                    };
                    if ok {
                        stack.push(inst.a as usize);
                    }
                }
                Op::Match => out.push(pc),
                _ => out.push(pc),
            }
        }
    }
}

impl Class {
    fn has(&self, ch: char) -> bool {
        self.ranges.iter().any(|&(a, b)| ch >= a && ch <= b)
    }
}

impl Comp<'_> {
    fn expr(&mut self) -> Result<Frag, ReError> {
        let mut left = self.concat()?;
        while self.eat('|') {
            let right = self.concat()?;
            let s = self.emit(Op::Split, left.start as u16, right.start as u16);
            let mut outs = left.outs;
            outs.extend(right.outs);
            left = Frag { start: s, outs };
        }
        Ok(left)
    }

    fn concat(&mut self) -> Result<Frag, ReError> {
        if self.done() || self.peek('|') || self.peek(')') {
            return Ok(self.empty());
        }
        let mut left = self.repeat()?;
        while !self.done() && !self.peek('|') && !self.peek(')') {
            let right = self.repeat()?;
            self.patch(&left.outs, right.start);
            left = Frag {
                start: left.start,
                outs: right.outs,
            };
        }
        Ok(left)
    }

    fn repeat(&mut self) -> Result<Frag, ReError> {
        let atom = self.atom()?;
        if self.eat('*') {
            return Ok(self.star(atom));
        }
        if self.eat('+') {
            let star = self.star(atom.clone());
            self.patch(&atom.outs, star.start);
            return Ok(Frag {
                start: atom.start,
                outs: star.outs,
            });
        }
        if self.eat('?') {
            return Ok(self.optional(atom));
        }
        if self.eat('{') {
            let m = self.number()?;
            let n = if self.eat(',') {
                if self.peek('}') {
                    None
                } else {
                    Some(self.number()?)
                }
            } else {
                Some(m)
            };
            if !self.eat('}') {
                return Err(ReError);
            }
            return self.brace(atom, m, n);
        }
        Ok(atom)
    }

    fn brace(&mut self, atom: Frag, m: u32, n: Option<u32>) -> Result<Frag, ReError> {
        if m > 64 || n.unwrap_or(m) > 64 || n.is_some_and(|n| n < m) {
            return Err(ReError);
        }
        let mut acc: Option<Frag> = None;
        for _ in 0..m {
            let cloned = self.clone_frag(&atom)?;
            acc = Some(self.chain(acc, cloned));
        }
        if let Some(max) = n {
            for _ in m..max {
                let cloned = self.clone_frag(&atom)?;
                let opt = self.optional(cloned);
                acc = Some(self.chain(acc, opt));
            }
        } else {
            let cloned = self.clone_frag(&atom)?;
            let star = self.star(cloned);
            acc = Some(self.chain(acc, star));
        }
        Ok(acc.unwrap_or_else(|| self.empty()))
    }

    fn chain(&mut self, left: Option<Frag>, right: Frag) -> Frag {
        let Some(left) = left else {
            return right;
        };
        self.patch(&left.outs, right.start);
        Frag {
            start: left.start,
            outs: right.outs,
        }
    }

    fn clone_frag(&mut self, frag: &Frag) -> Result<Frag, ReError> {

        let mut map = vec![u16::MAX; self.inst.len()];
        let mut stack = vec![frag.start];
        let mut order = Vec::new();
        while let Some(pc) = stack.pop() {
            if pc >= self.inst.len() || map[pc] != u16::MAX {
                continue;
            }
            map[pc] = 0;
            order.push(pc);
            let inst = self.inst[pc].clone();
            match inst.op {
                Op::Split => {
                    stack.push(inst.a as usize);
                    stack.push(inst.b as usize);
                }
                Op::Jump | Op::Bol | Op::Eol => stack.push(inst.a as usize),
                Op::Match => {}
                _ => stack.push(inst.a as usize),
            }
        }
        for pc in &order {
            let inst = self.inst[*pc].clone();
            let npc = self.emit(inst.op, inst.a, inst.b);
            map[*pc] = npc as u16;
        }
        for pc in &order {
            let npc = map[*pc] as usize;
            let remap = |x: u16| {
                if (x as usize) < map.len() && map[x as usize] != u16::MAX {
                    map[x as usize]
                } else {
                    x
                }
            };
            let inst = &mut self.inst[npc];
            match inst.op {
                Op::Split => {
                    inst.a = remap(inst.a);
                    inst.b = remap(inst.b);
                }
                Op::Jump | Op::Bol | Op::Eol => inst.a = remap(inst.a),
                Op::Match => {}
                _ => inst.a = remap(inst.a),
            }
        }
        let start = map[frag.start] as usize;
        let outs = self.dangling_from(start);
        Ok(Frag { start, outs })
    }

    fn dangling_from(&self, start: usize) -> Vec<(usize, u8)> {
        let mut outs = Vec::new();
        let mut seen = vec![false; self.inst.len()];
        let mut stack = vec![start];
        while let Some(pc) = stack.pop() {
            if pc >= self.inst.len() || seen[pc] {
                continue;
            }
            seen[pc] = true;
            let inst = &self.inst[pc];
            match inst.op {
                Op::Split => {
                    if inst.a == u16::MAX {
                        outs.push((pc, 0));
                    } else {
                        stack.push(inst.a as usize);
                    }
                    if inst.b == u16::MAX {
                        outs.push((pc, 1));
                    } else {
                        stack.push(inst.b as usize);
                    }
                }
                Op::Jump | Op::Bol | Op::Eol => {
                    if inst.a == u16::MAX {
                        outs.push((pc, 0));
                    } else {
                        stack.push(inst.a as usize);
                    }
                }
                Op::Match => {}
                _ => {
                    if inst.a == u16::MAX {
                        outs.push((pc, 0));
                    } else {
                        stack.push(inst.a as usize);
                    }
                }
            }
        }
        outs
    }

    fn atom(&mut self) -> Result<Frag, ReError> {
        if self.eat('(') {
            let e = self.expr()?;
            if !self.eat(')') {
                return Err(ReError);
            }
            return Ok(e);
        }
        if self.eat('[') {
            return self.class();
        }
        if self.eat('.') {
            let pc = self.emit(Op::Any, u16::MAX, 0);
            return Ok(Frag {
                start: pc,
                outs: vec![(pc, 0)],
            });
        }
        if self.eat('^') {
            let pc = self.emit(Op::Bol, u16::MAX, 0);
            return Ok(Frag {
                start: pc,
                outs: vec![(pc, 0)],
            });
        }
        if self.eat('$') {
            let pc = self.emit(Op::Eol, u16::MAX, 0);
            return Ok(Frag {
                start: pc,
                outs: vec![(pc, 0)],
            });
        }
        let ch = self.bump().ok_or(ReError)?;
        if ch == '\\' {
            return self.escape();
        }
        if matches!(ch, '*' | '+' | '?' | ')' | '|' | '{' | '}') {
            return Err(ReError);
        }
        Ok(self.lit(ch))
    }

    fn escape(&mut self) -> Result<Frag, ReError> {
        let ch = self.bump().ok_or(ReError)?;
        let op = match ch {
            'd' => Op::Digit,
            'D' => Op::Ndigit,
            'w' => Op::Word,
            'W' => Op::Nword,
            's' => Op::Space,
            'S' => Op::Nspace,
            'n' => return Ok(self.lit('\n')),
            't' => return Ok(self.lit('\t')),
            'r' => return Ok(self.lit('\r')),
            other => return Ok(self.lit(other)),
        };
        let pc = self.emit(op, u16::MAX, 0);
        Ok(Frag {
            start: pc,
            outs: vec![(pc, 0)],
        })
    }

    fn class(&mut self) -> Result<Frag, ReError> {
        let neg = self.eat('^');
        let mut ranges = Vec::new();
        if self.peek(']') {
            ranges.push((']', ']'));
            self.bump();
        }
        while !self.done() && !self.peek(']') {
            let a = self.class_char()?;
            if self.eat('-') && !self.peek(']') {
                let b = self.class_char()?;
                if b < a {
                    return Err(ReError);
                }
                ranges.push((a, b));
            } else {
                ranges.push((a, a));
            }
        }
        if !self.eat(']') {
            return Err(ReError);
        }
        let idx = self.classes.len();
        if idx > u16::MAX as usize {
            return Err(ReError);
        }
        self.classes.push(Class { ranges });
        let op = if neg { Op::Nclass } else { Op::Class };
        let pc = self.emit(op, u16::MAX, idx as u16);
        Ok(Frag {
            start: pc,
            outs: vec![(pc, 0)],
        })
    }

    fn class_char(&mut self) -> Result<char, ReError> {
        let ch = self.bump().ok_or(ReError)?;
        if ch == '\\' {
            let e = self.bump().ok_or(ReError)?;
            Ok(match e {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            })
        } else {
            Ok(ch)
        }
    }

    fn lit(&mut self, ch: char) -> Frag {
        let pc = self.emit(Op::Char, u16::MAX, ch as u32 as u16);

        if (ch as u32) > u16::MAX as u32 {
            let idx = self.classes.len();
            self.classes.push(Class {
                ranges: vec![(ch, ch)],
            });
            self.inst[pc] = Inst {
                op: Op::Class,
                a: u16::MAX,
                b: idx as u16,
            };
        }
        Frag {
            start: pc,
            outs: vec![(pc, 0)],
        }
    }

    fn star(&mut self, e: Frag) -> Frag {
        let s = self.emit(Op::Split, e.start as u16, u16::MAX);
        self.patch(&e.outs, s);
        Frag {
            start: s,
            outs: vec![(s, 1)],
        }
    }

    fn optional(&mut self, e: Frag) -> Frag {
        let s = self.emit(Op::Split, e.start as u16, u16::MAX);
        let mut outs = e.outs;
        outs.push((s, 1));
        Frag { start: s, outs }
    }

    fn empty(&mut self) -> Frag {
        let pc = self.emit(Op::Jump, u16::MAX, 0);
        Frag {
            start: pc,
            outs: vec![(pc, 0)],
        }
    }

    fn number(&mut self) -> Result<u32, ReError> {
        if !self.peek_digit() {
            return Err(ReError);
        }
        let mut n = 0u32;
        while self.peek_digit() {
            let d = self.bump().unwrap().to_digit(10).unwrap();
            n = n.saturating_mul(10).saturating_add(d);
        }
        Ok(n)
    }

    fn emit(&mut self, op: Op, a: u16, b: u16) -> usize {
        if self.inst.len() >= 1024 {
            self.err = true;
        }
        let pc = self.inst.len();
        self.inst.push(Inst { op, a, b });
        pc
    }

    fn patch(&mut self, outs: &[(usize, u8)], target: usize) {
        let t = target as u16;
        for &(pc, slot) in outs {
            if pc >= self.inst.len() {
                continue;
            }
            if slot == 0 {
                self.inst[pc].a = t;
            } else {
                self.inst[pc].b = t;
            }
        }
    }

    fn eat(&mut self, ch: char) -> bool {
        if self.peek(ch) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self, ch: char) -> bool {
        self.src.get(self.i) == Some(&ch)
    }

    fn peek_digit(&self) -> bool {
        self.src.get(self.i).is_some_and(|c| c.is_ascii_digit())
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.src.get(self.i).copied()?;
        self.i += 1;
        Some(c)
    }

    fn done(&self) -> bool {
        self.i >= self.src.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_and_class() {
        let re = Regex::compile(r"^[A-Z]-[0-9]+$").unwrap();
        assert!(re.is_match("A-123"));
        assert!(!re.is_match("a-123"));
        assert!(!re.is_match("A-"));
        assert!(!re.is_match("AA-1"));
    }
}
