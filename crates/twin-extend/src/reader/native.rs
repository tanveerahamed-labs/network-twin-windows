//! Two deliberately narrow fictional file grammars. The JSON Lines syntax is
//! flat and literal. No recursive parsing, generic value trees or float casts.
use super::{Profile, token};

#[derive(Clone, Copy, Debug)]
pub(super) struct Line<'a> {
    pub number: usize,
    start: usize,
    pub text: &'a str,
}

pub(super) fn lines(payload: &str) -> impl Iterator<Item = Line<'_>> {
    let mut offset = 0;
    payload
        .split_inclusive('\n')
        .enumerate()
        .map(move |(i, raw)| {
            let start = offset;
            offset += raw.len();
            // Only strip a CR as part of CRLF. A bare CR remains native data.
            let text = match raw.strip_suffix('\n') {
                Some(s) => s.strip_suffix('\r').unwrap_or(s),
                None => raw,
            };
            Line {
                number: i + 1,
                start,
                text,
            }
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Form {
    Text,
    String,
    Integer,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Cell<'a> {
    start: usize,
    raw: &'a str,
    form: Form,
}

impl<'a> Cell<'a> {
    pub fn value(self) -> &'a str {
        // The lexer admits only paired literal quotes around an ASCII token.
        match self.form {
            Form::String => self.raw.trim_matches('"'),
            _ => self.raw,
        }
    }

    fn literal(self) -> Option<Self> {
        (self.form == Form::String).then_some(self)
    }

    fn decimal(self) -> Option<u64> {
        let s = self.value();
        if s.is_empty() || s.len() > 20 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<u64>().ok()
    }

    pub fn describe(self) -> String {
        let form = match self.form {
            Form::Text => "text",
            Form::String => "string",
            Form::Integer => "integer",
        };
        format!(
            "{form} {} [{},{})",
            self.raw,
            self.start,
            self.start + self.raw.len()
        )
    }

    fn bounds(self) -> String {
        format!("[{},{})", self.start, self.start + self.raw.len())
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Row<'a> {
    pub line: Line<'a>,
    pub id: Cell<'a>,
    pub gate: Cell<'a>,
    pub counter: Cell<'a>,
    pub open: bool,
    pub octets: u64,
}

impl Row<'_> {
    pub fn agrees(self, other: Self) -> bool {
        self.open == other.open && self.octets == other.octets
    }

    pub fn describe(self) -> String {
        let normalized = if self.open { "open" } else { "shut" };
        let unit = if self.octets == 1 { "octet" } else { "octets" };
        format!(
            "{} reports {normalized} with {} {unit}. Lane {}, gate {}, counter {}.",
            self.line.describe(),
            self.octets,
            self.id.describe(),
            self.gate.describe(),
            self.counter.describe()
        )
    }

    pub fn index(self) -> String {
        format!(
            "{} {} {} {}",
            self.line.describe(),
            self.id.bounds(),
            self.gate.bounds(),
            self.counter.bounds()
        )
    }
}

pub(super) enum Record<'a> {
    Lane(Row<'a>),
    End(Cell<'a>, u64),
    Boundary,
}

const BAD_COUNTER: &str =
    "Octets require one to twenty decimal digits within the unsigned 64-bit range.";
const BAD_END: &str = "The terminal count must be an unsigned integer within the file grammar.";

impl<'a> Line<'a> {
    pub fn describe(self) -> String {
        format!(
            "Line {} [{},{})",
            self.number,
            self.start,
            self.start + self.text.len()
        )
    }

    fn words(self) -> impl Iterator<Item = Cell<'a>> {
        let mut offset = self.start;
        self.text.split(' ').map(move |raw| {
            let start = offset;
            offset += raw.len() + 1;
            Cell {
                start,
                raw,
                form: Form::Text,
            }
        })
    }

    /// The four attribution fields are target, context, scope and revision.
    pub fn header(self, profile: Profile) -> Option<[Cell<'a>; 4]> {
        match profile {
            Profile::Ribbon => {
                let mut words = self.words();
                if words.next()?.raw != "RIBBON" || words.next()?.raw != "3" {
                    return None;
                }
                let fields = [words.next()?, words.next()?, words.next()?, words.next()?];
                (words.next().is_none() && fields.iter().all(|cell| token(cell.raw)))
                    .then_some(fields)
            }
            Profile::Prism => {
                let object = Object::parse(self)?;
                if object.len() != 5 || object.get("schema")?.literal()?.value() != "prism-5" {
                    return None;
                }
                Some([
                    object.get("target")?.literal()?,
                    object.get("context")?.literal()?,
                    object.get("scope")?.literal()?,
                    object.get("revision")?.literal()?,
                ])
            }
        }
    }

    pub fn record(self, profile: Profile) -> Result<Record<'a>, &'static str> {
        let (record, other) = match profile {
            Profile::Ribbon => (self.ribbon(), Profile::Prism),
            Profile::Prism => (self.prism(), Profile::Ribbon),
        };
        // These two grammars have disjoint records. A complete header from
        // the other grammar can only end attribution, never select a reader.
        // Require the whole physical line, including every scope field.
        if record.is_err() && self.header(other).is_some() {
            return Ok(Record::Boundary);
        }
        record
    }

    fn ribbon(self) -> Result<Record<'a>, &'static str> {
        const BAD: &str =
            "Expected a Ribbon lane with four single-space fields or a terminal count.";
        let mut words = self.words();
        match words.next().ok_or(BAD)?.raw {
            "SEAL" => {
                let count = words.next().ok_or(BAD_END)?;
                if words.next().is_some() {
                    return Err(BAD_END);
                }
                Ok(Record::End(count, count.decimal().ok_or(BAD_END)?))
            }
            "RIBBON" => Ok(Record::Boundary),
            "LANE" => {
                let id = words.next().ok_or(BAD)?;
                let gate = words.next().ok_or(BAD)?;
                let counter = words.next().ok_or(BAD)?;
                if words.next().is_some() || !token(id.raw) {
                    return Err(BAD);
                }
                let open = match gate.raw {
                    "open" => true,
                    "shut" => false,
                    _ => return Err("Ribbon accepts open or shut as a gate."),
                };
                let octets = counter.decimal().ok_or(BAD_COUNTER)?;
                Ok(Record::Lane(Row {
                    line: self,
                    id,
                    gate,
                    counter,
                    open,
                    octets,
                }))
            }
            _ => Err(BAD),
        }
    }

    fn prism(self) -> Result<Record<'a>, &'static str> {
        const BAD: &str = "Expected a Prism object with unique literal lane, gate and octets fields or a terminal count.";
        let object = Object::parse(self).ok_or(BAD)?;
        if object.get("schema").is_some() {
            return Ok(Record::Boundary);
        }
        if let Some(count) = object.get("end") {
            if object.len() != 1 || count.form != Form::Integer {
                return Err(BAD_END);
            }
            return Ok(Record::End(count, count.decimal().ok_or(BAD_END)?));
        }
        if object.len() != 3 {
            return Err(BAD);
        }
        let id = object.get("lane").and_then(Cell::literal).ok_or(BAD)?;
        let gate = object.get("gate").and_then(Cell::literal).ok_or(BAD)?;
        let open = match gate.value() {
            "on" => true,
            "off" => false,
            _ => return Err("Prism accepts on or off as a gate."),
        };
        let counter = object.get("octets").ok_or(BAD)?;
        let octets = counter.decimal().ok_or(BAD_COUNTER)?;
        Ok(Record::Lane(Row {
            line: self,
            id,
            gate,
            counter,
            open,
            octets,
        }))
    }
}

/// This bounded subset of JSON has at most five members per object. The
/// number grammar is unsigned integers only. Quoted values and keys must be
/// unescaped tokens, so a nested value or a quoted report cannot be a row.
struct Object<'a> {
    fields: Vec<(&'a str, Cell<'a>)>,
}

impl<'a> Object<'a> {
    fn parse(line: Line<'a>) -> Option<Self> {
        let mut cursor = Cursor {
            rest: line.text,
            end: line.start + line.text.len(),
        };
        cursor.space();
        cursor.eat('{')?;
        let mut object = Self {
            fields: Vec::with_capacity(5),
        };
        loop {
            if object.len() == 5 {
                return None;
            }
            cursor.space();
            let key = cursor.string()?.value();
            if object.get(key).is_some() {
                return None;
            }
            cursor.space();
            cursor.eat(':')?;
            cursor.space();
            let value = if cursor.rest.starts_with('"') {
                cursor.string()?
            } else {
                cursor.integer()?
            };
            object.fields.push((key, value));
            cursor.space();
            if cursor.eat('}').is_some() {
                cursor.space();
                return cursor.rest.is_empty().then_some(object);
            }
            cursor.eat(',')?;
        }
    }

    fn get(&self, key: &str) -> Option<Cell<'a>> {
        self.fields.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }

    fn len(&self) -> usize {
        self.fields.len()
    }
}

struct Cursor<'a> {
    rest: &'a str,
    end: usize,
}

impl<'a> Cursor<'a> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t']);
    }

    fn eat(&mut self, c: char) -> Option<()> {
        self.rest = self.rest.strip_prefix(c)?;
        Some(())
    }

    fn string(&mut self) -> Option<Cell<'a>> {
        let original = self.rest;
        self.eat('"')?;
        let (value, tail) = self.rest.split_once('"')?;
        if !token(value) {
            return None;
        }
        self.rest = tail;
        Some(Cell {
            start: self.end - original.len(),
            raw: original.get(..original.len() - tail.len())?,
            form: Form::String,
        })
    }

    fn integer(&mut self) -> Option<Cell<'a>> {
        let digits = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        let raw = self.rest.get(..digits)?;
        if digits == 0 || digits > 20 || (digits > 1 && raw.starts_with('0')) {
            return None;
        }
        let start = self.end - self.rest.len();
        self.rest = self.rest.get(digits..)?;
        Some(Cell {
            start,
            raw,
            form: Form::Integer,
        })
    }
}
