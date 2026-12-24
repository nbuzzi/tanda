//! Random programs that follow the grammar and nothing else: names and types mean nothing in them.

/// The same numbers in every run
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides.max(1) as u64) as usize
    }
    fn pick<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.roll(all.len())]
    }
}

/// The parts are written with a space between all tokens. `spread` then puts something else there. `~` is a space where a line break
/// would mean something else.
pub struct Make {
    dice: Dice,
}

impl Make {
    pub fn new(seed: u64) -> Make {
        Make { dice: Dice::new(seed) }
    }

    pub fn source(&mut self) -> String {
        let tokens = self.program();
        self.spread(&tokens)
    }

    fn list(&mut self, most: usize, mut item: impl FnMut(&mut Self) -> String) -> String {
        let n = self.dice.roll(most + 1);
        let mut out = (0..n).map(|_| item(self)).collect::<Vec<_>>().join(" , ");
        if n > 0 && self.dice.roll(4) == 0 {
            out += " ,";
        }
        out
    }

    fn name(&mut self) -> String {
        self.dice.pick(&["a", "b", "row", "x1", "f", "r", "_y", "result", "needs", "test", "requires"]).into()
    }

    fn ty(&mut self, depth: usize) -> String {
        let d = depth.saturating_sub(1);
        match self.dice.roll(if depth == 0 { 3 } else { 11 }) {
            0 => "Int".into(),
            1 => "Row".into(),
            2 => "_".into(),
            3 => format!("[ {} ]", self.ty(d)),
            4 => format!("Option < {} >", self.ty(d)),
            5 => format!("{{ Str : {} }}", self.ty(d)),
            6 => format!("{{ a : {} , b : Int }}", self.ty(d)),
            7 => format!("( {} , {} )", self.ty(d), self.ty(d)),
            8 => format!("fn ( {} ) -> {}", self.ty(d), self.ty(d)),
            9 => format!("& mut {}", self.ty(d)),
            _ => format!("Vec < {} >", self.ty(d)),
        }
    }

    fn pat(&mut self, depth: usize) -> String {
        let d = depth.saturating_sub(1);
        match self.dice.roll(if depth == 0 { 6 } else { 11 }) {
            0 => "_".into(),
            1 => self.name(),
            2 => format!("- {}", self.dice.roll(9)),
            3 => "1 ..= 9".into(),
            4 => "10 ..".into(),
            5 => "None".into(),
            6 => format!("Some ( {} )", self.pat(d)),
            7 => format!("S :: A ( {} )", self.list(2, |m| m.pat(d))),
            8 => format!("( {} , {} )", self.pat(d), self.pat(d)),
            9 => format!("Row {{ a : {} , .. }}", self.pat(d)),
            _ => format!("{{ a , b : {} }}", self.pat(d)),
        }
    }

    fn block(&mut self, depth: usize) -> String {
        let mut out = String::from("{ ");
        for _ in 0..self.dice.roll(3) {
            out += &self.stmt(depth);
        }
        if self.dice.roll(2) == 0 {
            out += &format!("( {} ) ", self.expr(depth));
        }
        out + "}"
    }

    fn stmt(&mut self, depth: usize) -> String {
        let e = self.expr(depth);
        match self.dice.roll(6) {
            0 => format!("let {} = {e} ; ", self.pat(1)),
            1 => format!("let mut a : {} = {e} ; ", self.ty(2)),
            2 => format!("a . b {} {e} ; ", self.dice.pick(&["=", "+=", "%="])),
            3 => format!("for {} in ( {e} ) {} ", self.pat(1), self.block(depth.saturating_sub(1))),
            4 => format!("assert ( {e} ) , \"no\" ; "),
            _ => format!("let Some ( x ) = ( {e} ) else {{ return }} ; "),
        }
    }

    fn expr(&mut self, depth: usize) -> String {
        if depth == 0 {
            let leaves = [
                "1",
                "0x1f",
                "1.5",
                "1e9",
                "'c'",
                "r#\"\"x\"\"#",
                "\"//\"",
                "f\"{a+1:>3}#{f'{b}'}\"",
                "true",
                "a",
                "f",
                "None",
                "\"\"\"\n\ta\n\"\"\"",
                "{ : }",
                "[ ]",
                "( )",
                "S :: A",
            ];
            return self.dice.pick(&leaves).into();
        }
        let d = depth - 1;
        match self.dice.roll(24) {
            0..=3 => {
                let op = self.dice.pick(&["+", "-", "*", "/", "%", "&&", "||", "and", "or"]);
                format!("{} {op} {}", self.expr(d), self.expr(d))
            }
            4 => format!("( {} ) <= ( {} )", self.expr(d), self.expr(d)),
            5 => format!("{} {}", self.dice.pick(&["-", "!", "&", "*", "not"]), self.expr(d)),
            6 => format!("( {} ) . {} ( {} )", self.expr(d), self.name(), self.list(3, |m| m.expr(d))),
            7 => format!("a . b . 0 . 1 ? . json :: < {} > ( )", self.ty(2)),
            8 => format!("f~( {} )", self.list(3, |m| m.expr(d))),
            9 => format!("a~[ {} ]", self.expr(d)),
            10 => "a~[ 1 .. ]~[ ..= 2 ]~[ 1 : 2 ]".into(),
            11 => format!("[ {} ]", self.list(3, |m| m.expr(d))),
            12 => format!("Row {{ a : {} , b , .. base }}", self.expr(d)),
            13 => format!("( {{ a : {} }} )", self.expr(d)),
            14 => format!("( {{ \"a\" : {} , }} )", self.expr(d)),
            15 => format!("( | {} , c : {} | {} )", self.pat(1), self.ty(1), self.expr(d)),
            16 => format!("( || {} )", self.expr(d)),
            17 => format!("( if ( {} ) {} else {} )", self.expr(d), self.block(d), self.block(d)),
            18 => format!("( if let {} = a {} )", self.pat(1), self.block(d)),
            19 => {
                let arm = |m: &mut Make| format!("{} | {} if a => {}", m.pat(1), m.pat(1), m.expr(d));
                format!("( match a {{ {} }} )", self.list(3, arm))
            }
            20 => format!("( {} .. {} )", self.expr(0), self.expr(0)),
            21 => format!("( try {} )", self.block(d)),
            22 => format!("println ! ( \"{{}}{{}}\" , {} , {} )", self.expr(d), self.expr(d)),
            _ => format!("( loop {} )", self.block(d)),
        }
    }

    fn program(&mut self) -> String {
        let mut out = String::new();
        for _ in 0..1 + self.dice.roll(4) {
            out += &match self.dice.roll(9) {
                0 => "needs write ( \"a\" ) , exec ; ".to_string(),
                1 => format!("struct Row {{ a : {} , b : {} }} ", self.ty(2), self.ty(1)),
                2 => format!("enum S {{ A ( {} ) , B }} ", self.ty(2)),
                3 => format!("const K : {} = {} ; ", self.ty(1), self.expr(1)),
                4 => format!("test \"t\" {} ", self.block(2)),
                5 => {
                    let (a, b, c) = (self.ty(2), self.ty(2), self.expr(1));
                    format!("fn g ( a : {a} , b : Int ) -> {b} requires ( {c} ) , b ensures b {} ", self.block(2))
                }
                _ => self.stmt(3),
            };
        }
        out
    }

    /// Any space, line breaks and comments between the tokens
    fn spread(&mut self, tokens: &str) -> String {
        let mut out = String::new();
        let busy = self.dice.roll(6);
        for c in tokens.chars() {
            if !matches!(c, ' ' | '~') {
                out.push(c);
                continue;
            }
            let free = c == ' ';
            out += match self.dice.roll(if busy == 0 { 1 } else { 14 }) {
                3 if free => "\n",
                4 if free => "\n\n \n\t",
                5 if free && busy > 2 => " // one \"\n",
                6 if free && busy > 2 => "\n # two }\n  ",
                7 if free && busy > 3 => "/* three\n   ( */",
                8 if busy > 3 => " /* four /* */ */",
                9 => "   ",
                10 => " \t\r",
                _ => " ",
            };
        }
        out
    }
}
