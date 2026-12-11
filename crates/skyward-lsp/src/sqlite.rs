//! As much of SQLite's file format as one table needs: the rows of it, and
//! turning a state stored as 0 or 1 into the other without disturbing the
//! rest of the file.
//!
//! Nothing here runs SQL: it walks the table's b-tree, decodes the records
//! it finds, and writes back the one byte that says whether a module is
//! loaded. What it cannot do in place it refuses rather than guesses at.

use anyhow::{bail, ensure, Context, Result};

const MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// A table as the schema names it.
pub struct Table {
    pub name: String,
    pub root: u32,
    /// The column holding the name of the module, by its place in a row.
    pub named: usize,
    /// The column holding whether it is loaded.
    pub state: usize,
}

/// A database file, held whole: it is small, and what is written goes back
/// whole as well.
pub struct Db {
    data: Vec<u8>,
    page: usize,
    usable: usize,
}

/// One value of a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Value {
    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// A column stored as BOOLEAN: 0 is false, anything else true.
    pub fn boolean(&self) -> Option<bool> {
        match self {
            Value::Int(i) => Some(*i != 0),
            _ => None,
        }
    }
}

impl Db {
    /// The database `data` holds, if it is one this reader knows.
    pub fn open(data: Vec<u8>) -> Result<Db> {
        ensure!(data.len() >= 512, "the file is too short to be a database");
        ensure!(&data[..16] == MAGIC, "the file is not a database");
        let page = match u16::from_be_bytes([data[16], data[17]]) {
            1 => 65536,
            n => n as usize,
        };
        ensure!(page >= 512 && data.len() % page == 0, "the file is not a whole number of pages");
        let usable = page - data[20] as usize;
        ensure!(usable > 480, "the pages are too small to hold what they must");
        Ok(Db { data, page, usable })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    /// The tables and indexes the schema names.
    pub fn tables(&self) -> Result<Vec<Table>> {
        let mut out = Vec::new();
        for cell in self.leaves(1)? {
            let (row, _) = self.row(cell)?;
            let kind = row.first().and_then(Value::text).unwrap_or_default();
            if kind != "table" {
                continue;
            }
            let name = row.get(1).and_then(Value::text).unwrap_or_default().to_string();
            let Some(root) = row.get(3).and_then(|v| match v {
                Value::Int(i) => Some(*i),
                _ => None,
            }) else {
                continue;
            };
            let Some(Value::Text(sql)) = row.get(4) else { continue };
            if name.starts_with("sqlite_") {
                continue;
            }
            let Some(columns) = columns_of(sql) else { continue };
            let state = columns.iter().position(|c| c.eq_ignore_ascii_case("enabled"));
            let named = columns.iter().position(|c| {
                let c = c.to_ascii_lowercase();
                (c.contains("pkg") || c.contains("package")) && !c.contains("scope")
            });
            if let (Some(state), Some(named)) = (state, named) {
                out.push(Table { name, root: u32::try_from(root).context("a page number past the file")?, named, state });
            }
        }
        Ok(out)
    }

    /// Every row of the table at `root`, with where each column of it is
    /// written: a state that is 0 or 1 is one byte of the record's header.
    pub fn rows(&self, root: u32) -> Result<Vec<(Vec<Value>, Vec<usize>)>> {
        let mut out = Vec::new();
        for cell in self.leaves(root)? {
            out.push(self.row(cell)?);
        }
        Ok(out)
    }

    /// Whether the value at `at` is a state a byte can turn over, and what
    /// that byte would become.
    pub fn flip(&mut self, at: usize, on: bool) -> Result<()> {
        let mut i = at;
        let stored = self.varint(&mut i)?;
        match stored {
            8 | 9 => {
                ensure!(i == at + 1, "the state is stored in more than one byte");
                self.data[at] = match on {
                    true => 9,
                    false => 8,
                };
                Ok(())
            }
            other => bail!("the state is stored as a value of kind {other}, which this cannot turn over in place"),
        }
    }

    /// The cells of the table at `root`, in the order the file holds them.
    fn leaves(&self, root: u32) -> Result<Vec<usize>> {
        let mut out = Vec::new();
        let mut todo = vec![root];
        while let Some(page) = todo.pop() {
            let (kind, cells, right) = self.header(page)?;
            match kind {
                13 => out.extend(cells),
                5 => {
                    for cell in cells {
                        todo.push(self.at(cell)?);
                    }
                    todo.push(right.with_context(|| format!("the page {page} names no right child"))?);
                }
                other => bail!("the page {page} is of kind {other}, where a table's rows are"),
            }
        }
        Ok(out)
    }

    /// What a page says: its kind, where its cells are, and its right child
    /// where an inner page names one.
    fn header(&self, page: u32) -> Result<(u8, Vec<usize>, Option<u32>)> {
        let base = self.page(page)?;
        // The first page begins after the file header.
        let off = base + if page == 1 { 100 } else { 0 };
        ensure!(off + 12 <= self.data.len(), "a page header past the file");
        let kind = self.data[off];
        let cells = self.u16(off + 3) as usize;
        let width = match kind {
            2 | 5 => 12,
            10 | 13 => 8,
            other => bail!("a page of kind {other}"),
        };
        ensure!(off + width + 2 * cells <= self.data.len(), "a page whose cells run past the file");
        let mut out = Vec::with_capacity(cells);
        for k in 0..cells {
            out.push(base + self.u16(off + width + 2 * k) as usize);
        }
        let right = match kind {
            2 | 5 => Some(self.u32(off + 8)),
            _ => None,
        };
        Ok((kind, out, right))
    }

    /// The page an inner cell names.
    fn at(&self, cell: usize) -> Result<u32> {
        ensure!(cell + 4 <= self.data.len(), "a cell past the file");
        Ok(self.u32(cell))
    }

    /// A row and where each of its columns is: the place of its record's
    /// own header within the file.
    fn row(&self, cell: usize) -> Result<(Vec<Value>, Vec<usize>)> {
        let mut i = cell;
        let len = self.varint(&mut i)? as usize;
        let _rowid = self.varint(&mut i)?;
        let start = i;
        let body = self.record(start, len)?;
        let mut h = 0usize;
        let header = varint(&body, &mut h)? as usize;
        let mut kinds = Vec::new();
        let mut at = Vec::new();
        while h < header {
            let here = h;
            kinds.push(varint(&body, &mut h)?);
            at.push(start + here);
        }
        let mut values = Vec::with_capacity(kinds.len());
        let mut b = header;
        for kind in &kinds {
            let (value, width) = value_of(&body, b, *kind)?;
            values.push(value);
            b += width;
        }
        Ok((values, at))
    }

    /// A record, reading on through the pages an overflow runs into.
    fn record(&self, start: usize, len: usize) -> Result<Vec<u8>> {
        let most = self.usable - 35;
        if len <= most {
            ensure!(start + len <= self.data.len(), "a record past the file");
            return Ok(self.data[start..start + len].to_vec());
        }
        let least = (self.usable - 12) * 32 / 255 - 23;
        let mut local = least + (len - least) % (self.usable - 4);
        if local > most {
            local = least;
        }
        ensure!(start + local + 4 <= self.data.len(), "a record past the file");
        let mut out = Vec::with_capacity(len);
        out.extend_from_slice(&self.data[start..start + local]);
        let mut next = self.u32(start + local);
        while out.len() < len {
            ensure!(next != 0, "an overflow chain that ends early");
            let base = self.page(next)?;
            next = self.u32(base);
            let take = (len - out.len()).min(self.usable - 4);
            ensure!(base + 4 + take <= self.data.len(), "an overflow page past the file");
            out.extend_from_slice(&self.data[base + 4..base + 4 + take]);
        }
        Ok(out)
    }

    fn page(&self, page: u32) -> Result<usize> {
        ensure!(page >= 1, "a page number of 0");
        let at = (page as usize - 1) * self.page;
        ensure!(at + self.page <= self.data.len(), "the page {page} is past the file");
        Ok(at)
    }

    fn u16(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.data[at], self.data[at + 1]])
    }

    fn u32(&self, at: usize) -> u32 {
        u32::from_be_bytes([self.data[at], self.data[at + 1], self.data[at + 2], self.data[at + 3]])
    }

    fn varint(&self, at: &mut usize) -> Result<u64> {
        varint(&self.data, at)
    }
}

fn varint(b: &[u8], at: &mut usize) -> Result<u64> {
    let mut out = 0u64;
    for k in 0..9 {
        let byte = *b.get(*at).context("a number past the end of a record")?;
        *at += 1;
        out = (out << 7) | (byte & 0x7f) as u64;
        if byte & 0x80 == 0 {
            return Ok(out);
        }
        if k == 8 {
            break;
        }
    }
    bail!("a number longer than any SQLite writes")
}

fn value_of(b: &[u8], at: usize, kind: u64) -> Result<(Value, usize)> {
    let take = |n: usize| -> Result<&[u8]> {
        b.get(at..at + n).with_context(|| format!("a value of {n} bytes past the end of a record"))
    };
    Ok(match kind {
        0 => (Value::Null, 0),
        1 => (Value::Int(take(1)?[0] as i8 as i64), 1),
        2 => (Value::Int(i16::from_be_bytes(take(2)?.try_into().expect("two bytes")) as i64), 2),
        3 => {
            let s = take(3)?;
            let n = i32::from_be_bytes([if s[0] & 0x80 == 0 { 0 } else { 0xff }, s[0], s[1], s[2]]);
            (Value::Int(n as i64), 3)
        }
        4 => (Value::Int(i32::from_be_bytes(take(4)?.try_into().expect("four bytes")) as i64), 4),
        5 => {
            let s = take(6)?;
            let mut all = [if s[0] & 0x80 == 0 { 0 } else { 0xff }; 8];
            all[2..].copy_from_slice(s);
            (Value::Int(i64::from_be_bytes(all)), 6)
        }
        6 => (Value::Int(i64::from_be_bytes(take(8)?.try_into().expect("eight bytes"))), 8),
        7 => (Value::Real(f64::from_be_bytes(take(8)?.try_into().expect("eight bytes"))), 8),
        8 => (Value::Int(0), 0),
        9 => (Value::Int(1), 0),
        10 | 11 => bail!("a value of kind {kind}, which is reserved"),
        n if n % 2 == 0 => {
            let len = ((n - 12) / 2) as usize;
            (Value::Blob(take(len)?.to_vec()), len)
        }
        n => {
            let len = ((n - 13) / 2) as usize;
            let text = std::str::from_utf8(take(len)?).context("a string that is not UTF-8")?;
            (Value::Text(text.to_string()), len)
        }
    })
}

/// The names a `CREATE TABLE` gives its columns, in order.
fn columns_of(sql: &str) -> Option<Vec<String>> {
    let open = sql.find('(')?;
    let mut depth = 0usize;
    let mut end = None;
    for (i, c) in sql[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let body = &sql[open + 1..end?];
    let mut out = Vec::new();
    let mut part = String::new();
    let mut depth = 0usize;
    let mut quoted: Option<char> = None;
    for c in body.chars() {
        match quoted {
            Some(q) => {
                part.push(c);
                if c == q {
                    quoted = None;
                }
                continue;
            }
            None => match c {
                '\'' | '"' | '`' | '[' => {
                    quoted = Some(match c {
                        '[' => ']',
                        other => other,
                    });
                    part.push(c);
                    continue;
                }
                _ => {}
            },
        }
        match c {
            '(' => {
                depth += 1;
                part.push(c);
            }
            ')' => {
                depth -= 1;
                part.push(c);
            }
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut part));
            }
            _ => part.push(c),
        }
    }
    out.push(part);
    let mut names = Vec::new();
    for part in out {
        let first = part.trim().split_whitespace().next().unwrap_or_default();
        if first.is_empty() {
            continue;
        }
        let bare = first.trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']');
        if matches!(
            bare.to_ascii_uppercase().as_str(),
            "PRIMARY" | "UNIQUE" | "CHECK" | "FOREIGN" | "CONSTRAINT"
        ) {
            continue;
        }
        names.push(bare.to_string());
    }
    Some(names)
}
