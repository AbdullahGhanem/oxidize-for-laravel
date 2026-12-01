//! The grammar follows PHP's `ext/standard/var_unserializer.re`, and the expected values come
//! from `fixtures/php-serialize.json`.

use super::{Error, ErrorKind, Limits, PhpKey, PhpObject, PhpValue};

/// The smallest serialized array entry is `i:0;N;`.
const MIN_ENTRY_SIZE: usize = 6;

pub(super) struct Parser<'a> {
    input: &'a [u8],
    position: usize,
    limits: Limits,
}

impl<'a> Parser<'a> {
    pub(super) fn new(input: &'a [u8], limits: Limits) -> Result<Self, Error> {
        if input.len() > limits.max_size {
            return Err(Error {
                offset: 0,
                kind: ErrorKind::TooLarge,
            });
        }

        Ok(Self {
            input,
            position: 0,
            limits,
        })
    }

    pub(super) fn parse(mut self) -> Result<PhpValue, Error> {
        let value = self.value(0)?;

        if self.position != self.input.len() {
            return Err(self.error(ErrorKind::TrailingData));
        }

        Ok(value)
    }

    fn value(&mut self, depth: usize) -> Result<PhpValue, Error> {
        let start = self.position;
        let kind = self.next()?;

        if kind == b'N' {
            self.expect(b';')?;
            return Ok(PhpValue::Null);
        }

        self.expect(b':')?;

        match kind {
            b'b' => {
                let value = match self.next()? {
                    b'0' => false,
                    b'1' => true,
                    _ => return Err(self.error_at(self.position - 1, ErrorKind::UnexpectedByte)),
                };
                self.expect(b';')?;

                Ok(PhpValue::Bool(value))
            }
            b'i' => {
                let value = self.int(b';')?;

                Ok(PhpValue::Int(value))
            }
            b'd' => self.float().map(PhpValue::Float),
            b's' => {
                let bytes = self.quoted()?;
                self.expect(b';')?;

                Ok(PhpValue::String(bytes))
            }
            b'a' => {
                self.check_depth(depth, start)?;
                let entries = self.entries(depth)?;

                Ok(PhpValue::Array(entries))
            }
            b'O' => {
                self.check_depth(depth, start)?;
                let class = self.quoted()?;
                self.expect(b':')?;
                let properties = self.entries(depth)?;

                Ok(PhpValue::Object(PhpObject { class, properties }))
            }
            b'E' => {
                let content = self.quoted()?;
                self.expect(b';')?;

                let separator = content
                    .iter()
                    .position(|&byte| byte == b':')
                    .ok_or_else(|| self.error_at(start, ErrorKind::UnexpectedByte))?;

                Ok(PhpValue::Enum {
                    class: content[..separator].to_vec(),
                    case: content[separator + 1..].to_vec(),
                })
            }
            b'R' | b'r' => {
                let index = self.unsigned(b';')?;
                if index == 0 {
                    return Err(self.error_at(start, ErrorKind::InvalidReference));
                }

                Ok(if kind == b'R' {
                    PhpValue::Reference(index)
                } else {
                    PhpValue::ObjectReference(index)
                })
            }
            b'C' => Err(self.error_at(start, ErrorKind::CustomObject)),
            _ => Err(self.error_at(start, ErrorKind::UnexpectedByte)),
        }
    }

    /// `count:{key value ...}`, shared by arrays and objects.
    fn entries(&mut self, depth: usize) -> Result<Vec<(PhpKey, PhpValue)>, Error> {
        let count = self.unsigned(b':')?;
        self.expect(b'{')?;

        // Never trust the count for allocation: each entry takes at least MIN_ENTRY_SIZE bytes...
        let remaining = self.input.len() - self.position;
        let count = usize::try_from(count)
            .ok()
            .filter(|&count| count <= remaining / MIN_ENTRY_SIZE)
            .ok_or_else(|| self.error(ErrorKind::UnexpectedEnd))?;

        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let key = self.key()?;
            let value = self.value(depth + 1)?;
            entries.push((key, value));
        }

        self.expect(b'}')?;

        Ok(entries)
    }

    /// Keys are only `i:` or `s:`, parsed without recursing so a nested key can't bypass the
    /// depth limit.
    fn key(&mut self) -> Result<PhpKey, Error> {
        let start = self.position;
        let kind = self.next()?;
        if !matches!(kind, b'i' | b's') {
            return Err(self.error_at(start, ErrorKind::InvalidKey));
        }
        self.expect(b':')?;

        if kind == b'i' {
            return Ok(PhpKey::Int(self.int(b';')?));
        }

        let bytes = self.quoted()?;
        self.expect(b';')?;

        Ok(PhpKey::String(bytes))
    }

    fn check_depth(&self, depth: usize, start: usize) -> Result<(), Error> {
        if depth + 1 > self.limits.max_depth {
            return Err(self.error_at(start, ErrorKind::TooDeep));
        }

        Ok(())
    }

    /// `len:"bytes"`, where `len` counts bytes.
    fn quoted(&mut self) -> Result<Vec<u8>, Error> {
        let length = self.unsigned(b':')?;
        self.expect(b'"')?;

        let start = self.position;
        let end = usize::try_from(length)
            .ok()
            .and_then(|length| start.checked_add(length))
            .filter(|&end| end <= self.input.len())
            .ok_or_else(|| self.error(ErrorKind::UnexpectedEnd))?;

        self.position = end;
        self.expect(b'"')?;

        Ok(self.input[start..end].to_vec())
    }

    /// `[+-]?[0-9]+` followed by `terminator`, within `i64`.
    fn int(&mut self, terminator: u8) -> Result<i64, Error> {
        let start = self.position;
        let token = self.token(terminator)?;
        let digits = token
            .strip_prefix(b"+")
            .or_else(|| token.strip_prefix(b"-"))
            .unwrap_or(token);

        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return Err(self.error_at(start, ErrorKind::InvalidNumber));
        }

        let text = std::str::from_utf8(token)
            .map_err(|_| self.error_at(start, ErrorKind::InvalidNumber))?;
        text.parse()
            .map_err(|_| self.error_at(start, ErrorKind::InvalidNumber))
    }

    /// `[0-9]+` followed by `terminator`, for lengths, counts and reference indexes.
    fn unsigned(&mut self, terminator: u8) -> Result<u64, Error> {
        let start = self.position;
        let token = self.token(terminator)?;

        if token.is_empty() || !token.iter().all(u8::is_ascii_digit) {
            return Err(self.error_at(start, ErrorKind::InvalidNumber));
        }

        let text = std::str::from_utf8(token)
            .map_err(|_| self.error_at(start, ErrorKind::InvalidNumber))?;
        text.parse()
            .map_err(|_| self.error_at(start, ErrorKind::InvalidNumber))
    }

    /// `d:` values: decimal numbers with an optional exponent, `INF`, `-INF` or `NAN`.
    fn float(&mut self) -> Result<f64, Error> {
        let start = self.position;
        let token = self.token(b';')?;

        match token {
            b"INF" => return Ok(f64::INFINITY),
            b"-INF" => return Ok(f64::NEG_INFINITY),
            b"NAN" => return Ok(f64::NAN),
            _ => {}
        }

        // Restrict the characters so Rust's parser can't accept spellings PHP rejects, such as
        // "inf" or "infinity"...
        let valid = token.iter().any(u8::is_ascii_digit)
            && token.iter().all(|byte| {
                byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.' | b'e' | b'E')
            });
        if !valid {
            return Err(self.error_at(start, ErrorKind::InvalidNumber));
        }

        let text = std::str::from_utf8(token)
            .map_err(|_| self.error_at(start, ErrorKind::InvalidNumber))?;
        text.parse()
            .map_err(|_| self.error_at(start, ErrorKind::InvalidNumber))
    }

    /// The bytes up to `terminator`, consuming the terminator.
    fn token(&mut self, terminator: u8) -> Result<&'a [u8], Error> {
        let start = self.position;
        let length = self.input[start..]
            .iter()
            .position(|&byte| byte == terminator)
            .ok_or_else(|| self.error_at(self.input.len(), ErrorKind::UnexpectedEnd))?;

        self.position = start + length + 1;

        Ok(&self.input[start..start + length])
    }

    fn next(&mut self) -> Result<u8, Error> {
        let byte = *self
            .input
            .get(self.position)
            .ok_or_else(|| self.error(ErrorKind::UnexpectedEnd))?;
        self.position += 1;

        Ok(byte)
    }

    fn expect(&mut self, expected: u8) -> Result<(), Error> {
        let start = self.position;
        if self.next()? != expected {
            return Err(self.error_at(start, ErrorKind::UnexpectedByte));
        }

        Ok(())
    }

    const fn error(&self, kind: ErrorKind) -> Error {
        self.error_at(self.position, kind)
    }

    const fn error_at(&self, offset: usize, kind: ErrorKind) -> Error {
        Error { offset, kind }
    }
}
