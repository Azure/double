//! The `ServerCertificate` database of a Chromium browser profile, read and written in the SQLite
//! file format (<https://www.sqlite.org/fileformat2.html>). Chromium keeps the certificates a
//! person adds to a profile in it. The schema and format here are the ones Microsoft Edge
//! 159.0.4402.55 on Linux creates and reads, which they were checked against.
//!
//! The writer makes a whole database of five pages: the schema, the `meta` table and its index,
//! and the `certificates` table and its index. The reader reads only what Azure Double needs to
//! decide whether to change a database: the hash of each certificate and whether its trust
//! settings are the ones Azure Double writes, and the root Azure Double recorded in `meta`. It
//! refuses any database whose tables don't each fit in one page.

const PAGE_SIZE: usize = 4096;
const MAGIC: &[u8; 16] = b"SQLite format 3\0";
const TABLE_LEAF: u8 = 0x0d;
const INDEX_LEAF: u8 = 0x0a;
const PAGE_DAMAGED: &str = "a table page is damaged";

const META_SQL: &str =
    "CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR)";
const CERTIFICATES_SQL: &str = "CREATE TABLE certificates(sha256hash_hex TEXT PRIMARY KEY,\
der_cert BLOB NOT NULL,trust_settings BLOB NOT NULL)";

/// The `meta` key under which Azure Double records the hash of the root it wrote.
const ROOT_KEY: &str = "azure_double_root";

/// The `CertificateMetadata` message that marks a certificate trusted: field 1, `trust`, holding
/// field 1, `trust_type`, set to `CERTIFICATE_TRUST_TYPE_TRUSTED` (3). Blocking the certificate
/// in the browser sets `CERTIFICATE_TRUST_TYPE_DISTRUSTED` (2) instead.
const TRUSTED: &[u8] = &[0x0a, 0x02, 0x08, 0x03];

#[derive(Debug, PartialEq)]
enum Value<'a> {
    Null,
    Integer(i64),
    Text(&'a [u8]),
    Blob(&'a [u8]),
}

/// A certificate in a `ServerCertificate` database.
#[derive(Debug, PartialEq)]
pub(super) struct Certificate {
    /// Its SHA-256 hash, in lowercase hexadecimal.
    pub(super) hash: String,
    /// The certificate in DER form, or nothing when its row doesn't hold it as a blob.
    pub(super) der: Vec<u8>,
    /// Whether its trust settings are exactly the ones Azure Double writes, which mark it
    /// trusted with no other setting.
    pub(super) trusted: bool,
}

/// What a `ServerCertificate` database holds, as far as Azure Double needs to know.
#[derive(Debug, PartialEq)]
pub(super) struct Contents {
    /// Each certificate in the database.
    pub(super) certificates: Vec<Certificate>,
    /// The hash of the root Azure Double wrote, if it wrote this database.
    pub(super) azure_double_root: Option<String>,
}

/// A database that holds only `der`, trusted, with `hash` as its hash.
pub(super) fn database(hash: &str, der: &[u8]) -> Result<Vec<u8>, String> {
    let text = |text: &'static str| Value::Text(text.as_bytes());
    // Each table and index starts on the page after its row in the schema.
    let schema = [
        ("meta", "meta", Some(META_SQL)),
        ("sqlite_autoindex_meta_1", "meta", None),
        ("certificates", "certificates", Some(CERTIFICATES_SQL)),
        ("sqlite_autoindex_certificates_1", "certificates", None),
    ];
    let schema: Vec<_> = (1..)
        .zip(schema)
        .map(|(rowid, (name, table, sql))| {
            let kind = if sql.is_some() { "table" } else { "index" };
            let sql = sql.map_or(Value::Null, text);
            let row = [
                text(kind),
                text(name),
                text(table),
                Value::Integer(rowid + 1),
                sql,
            ];
            table_cell(rowid, &record(&row))
        })
        .collect();
    let meta = [
        ("version", "1"),
        ("last_compatible_version", "1"),
        (ROOT_KEY, hash),
    ];
    let meta_rows: Vec<_> = (1..)
        .zip(meta)
        .map(|(rowid, (key, value))| {
            table_cell(rowid, &record(&[text(key), Value::Text(value.as_bytes())]))
        })
        .collect();
    // The index on `meta` lists its keys in byte order, as SQLite's BINARY collation sorts them.
    let mut keys: Vec<_> = (1..).zip(meta.map(|(key, _)| key)).collect();
    keys.sort_by_key(|&(_, key)| key);
    let meta_index: Vec<_> = keys
        .into_iter()
        .map(|(rowid, key)| index_cell(&[text(key), Value::Integer(rowid)]))
        .collect();
    let certificate = table_cell(
        1,
        &record(&[
            Value::Text(hash.as_bytes()),
            Value::Blob(der),
            Value::Blob(TRUSTED),
        ]),
    );
    // A table cell larger than this would need an overflow page, which the writer doesn't make.
    if certificate.len() > PAGE_SIZE - 35 {
        return Err(format!(
            "The installation root certificate is {} bytes, more than a browser profile's \
             certificate database page holds.",
            der.len()
        ));
    }
    let certificate_index = index_cell(&[Value::Text(hash.as_bytes()), Value::Integer(1)]);

    let mut file = header();
    file.extend(page(TABLE_LEAF, &schema, 100));
    file.extend(page(TABLE_LEAF, &meta_rows, 0));
    file.extend(page(INDEX_LEAF, &meta_index, 0));
    file.extend(page(TABLE_LEAF, &[certificate], 0));
    file.extend(page(INDEX_LEAF, &[certificate_index], 0));
    Ok(file)
}

/// The 100-byte database header, which takes the start of the first page.
fn header() -> Vec<u8> {
    let mut header = vec![0; 100];
    header[..16].copy_from_slice(MAGIC);
    header[16..18].copy_from_slice(&u16::try_from(PAGE_SIZE).expect("4096").to_be_bytes());
    // Rollback journal for writing and reading, no reserved bytes, and the fixed payload
    // fractions.
    header[18..24].copy_from_slice(&[1, 1, 0, 64, 32, 32]);
    let words: [(usize, u32); 6] = [
        (24, 1), // change counter
        (28, 5), // pages in the database
        (40, 1), // schema cookie
        (44, 4), // schema format
        (56, 1), // text encoding: UTF-8
        (92, 1), // the change counter the page count is valid for
    ];
    for (offset, word) in words {
        header[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
    }
    header[96..100].copy_from_slice(&3_045_000_u32.to_be_bytes());
    header
}

/// A leaf page of `kind` holding `cells`, whose header starts at `start`.
fn page(kind: u8, cells: &[Vec<u8>], start: usize) -> Vec<u8> {
    let mut page = vec![0; PAGE_SIZE - start];
    page[0] = kind;
    let count = u16::try_from(cells.len()).expect("a few cells");
    page[3..5].copy_from_slice(&count.to_be_bytes());
    let mut content = PAGE_SIZE;
    for (index, cell) in cells.iter().enumerate() {
        content -= cell.len();
        page[content - start..content - start + cell.len()].copy_from_slice(cell);
        let pointer = 8 + 2 * index;
        let offset = u16::try_from(content).expect("an offset in the page");
        page[pointer..pointer + 2].copy_from_slice(&offset.to_be_bytes());
    }
    let content = u16::try_from(content).expect("an offset in the page");
    page[5..7].copy_from_slice(&content.to_be_bytes());
    page
}

fn table_cell(rowid: i64, payload: &[u8]) -> Vec<u8> {
    let mut cell = Vec::new();
    varint(payload.len() as u64, &mut cell);
    varint(rowid.unsigned_abs(), &mut cell);
    cell.extend_from_slice(payload);
    cell
}

fn index_cell(values: &[Value<'_>]) -> Vec<u8> {
    let payload = record(values);
    let mut cell = Vec::new();
    varint(payload.len() as u64, &mut cell);
    cell.extend(payload);
    cell
}

/// A record: its header, a serial type for each value, then the values. Integers are the small
/// row IDs and page numbers this writer stores, one byte each.
fn record(values: &[Value<'_>]) -> Vec<u8> {
    let mut types = Vec::new();
    let mut body = Vec::new();
    for value in values {
        match *value {
            Value::Null => types.push(0),
            Value::Integer(integer) => {
                types.push(1);
                body.push(u8::try_from(integer).expect("a one-byte integer"));
            }
            Value::Text(bytes) => {
                varint(2 * bytes.len() as u64 + 13, &mut types);
                body.extend_from_slice(bytes);
            }
            Value::Blob(bytes) => {
                varint(2 * bytes.len() as u64 + 12, &mut types);
                body.extend_from_slice(bytes);
            }
        }
    }
    let mut record = Vec::new();
    varint(types.len() as u64 + 1, &mut record);
    assert_eq!(record.len(), 1, "a record header shorter than 128 bytes");
    record.extend(types);
    record.extend(body);
    record
}

/// Appends `value` as a SQLite variable-length integer: seven bits a byte, most significant
/// first, with the high bit set on every byte but the last. It covers values below 2^56.
fn varint(value: u64, out: &mut Vec<u8>) {
    let mut bytes = vec![(value & 0x7f) as u8];
    let mut rest = value >> 7;
    while rest > 0 {
        bytes.push((rest & 0x7f) as u8 | 0x80);
        rest >>= 7;
    }
    assert!(bytes.len() <= 8, "a value below 2^56");
    out.extend(bytes.iter().rev());
}

/// Reads the certificates in `file` and the root Azure Double recorded, or says why it can't.
pub(super) fn read(file: &[u8]) -> Result<Contents, &'static str> {
    if file.len() < 100 || &file[..16] != MAGIC {
        return Err("it isn't a SQLite database");
    }
    let page_size = match u16::from_be_bytes([file[16], file[17]]) {
        1 => 65536,
        size => usize::from(size),
    };
    if file[18] != 1 || file[19] != 1 {
        return Err("it uses a write-ahead log");
    }
    if file[20] != 0 || file[56..60] != [0, 0, 0, 1] || page_size < 512 {
        return Err("it uses a page layout or text encoding Azure Double doesn't read");
    }
    let page = |number: i64| {
        let number = usize::try_from(number).ok().filter(|&number| number > 0);
        let start = number.and_then(|number| (number - 1).checked_mul(page_size));
        let end = start.and_then(|start| start.checked_add(page_size));
        let (Some(start), Some(end)) = (start, end) else {
            return Err(PAGE_DAMAGED);
        };
        file.get(start..end)
            .ok_or("a table starts past the end of the file")
    };
    let rows = |number: i64| {
        let start = if number == 1 { 100 } else { 0 };
        page(number).and_then(|page| table_leaf(page, start))
    };
    let (mut meta, mut certificates) = (None, None);
    for (_, payload) in rows(1)? {
        let fields = fields(payload)?;
        match fields.as_slice() {
            [
                Value::Text(b"table"),
                Value::Text(b"meta"),
                _,
                Value::Integer(root),
                Value::Text(sql),
            ] if *sql == META_SQL.as_bytes() => {
                meta = Some(*root);
            }
            [
                Value::Text(b"table"),
                Value::Text(b"certificates"),
                _,
                Value::Integer(root),
                Value::Text(sql),
            ] if *sql == CERTIFICATES_SQL.as_bytes() => certificates = Some(*root),
            _ => {}
        }
    }
    let (Some(meta), Some(certificates)) = (meta, certificates) else {
        return Err("it doesn't have the tables of a browser certificate database");
    };
    let mut contents = Contents {
        certificates: Vec::new(),
        azure_double_root: None,
    };
    for (_, payload) in rows(certificates)? {
        let fields = fields(payload)?;
        let Some(Value::Text(hash)) = fields.first() else {
            return Err("a certificate has no hash");
        };
        contents.certificates.push(Certificate {
            hash: String::from_utf8_lossy(hash).into_owned(),
            der: match fields.get(1) {
                Some(Value::Blob(der)) => der.to_vec(),
                _ => Vec::new(),
            },
            trusted: fields.get(2) == Some(&Value::Blob(TRUSTED)),
        });
    }
    for (_, payload) in rows(meta)? {
        if let [Value::Text(key), Value::Text(value)] = fields(payload)?.as_slice()
            && *key == ROOT_KEY.as_bytes()
        {
            contents.azure_double_root = Some(String::from_utf8_lossy(value).into_owned());
        }
    }
    Ok(contents)
}

/// The row ID and payload of each cell in a table leaf page whose header starts at `start`.
fn table_leaf(page: &[u8], start: usize) -> Result<Vec<(i64, &[u8])>, &'static str> {
    const DAMAGED: &str = PAGE_DAMAGED;
    let header = page.get(start..start + 8).ok_or(DAMAGED)?;
    if header[0] != TABLE_LEAF {
        return Err("a table spans more than one page");
    }
    let count = usize::from(u16::from_be_bytes([header[3], header[4]]));
    let mut rows = Vec::with_capacity(count);
    for index in 0..count {
        let pointer = start + 8 + 2 * index;
        let pointer = page.get(pointer..pointer + 2).ok_or(DAMAGED)?;
        let mut at = usize::from(u16::from_be_bytes([pointer[0], pointer[1]]));
        let length = read_varint(page, &mut at).ok_or(DAMAGED)?;
        let rowid = read_varint(page, &mut at).ok_or(DAMAGED)?;
        let length = usize::try_from(length).ok().ok_or(DAMAGED)?;
        if length > page.len() - 35 {
            return Err("a row spans more than one page");
        }
        let payload = page.get(at..at + length).ok_or(DAMAGED)?;
        rows.push((rowid.cast_signed(), payload));
    }
    Ok(rows)
}

/// The values in a record.
fn fields(payload: &[u8]) -> Result<Vec<Value<'_>>, &'static str> {
    const DAMAGED: &str = "a row is damaged";
    let mut at = 0;
    let header_length = read_varint(payload, &mut at).ok_or(DAMAGED)?;
    let header_end = usize::try_from(header_length)
        .ok()
        .filter(|&end| end <= payload.len())
        .ok_or(DAMAGED)?;
    let mut body = header_end;
    let mut values = Vec::new();
    while at < header_end {
        let serial = read_varint(payload, &mut at).ok_or(DAMAGED)?;
        let size = match serial {
            0 | 8 | 9 => 0,
            1 => 1,
            2 => 2,
            3 => 3,
            4 => 4,
            5 => 6,
            6 => 8,
            12.. => usize::try_from((serial - 12) / 2).ok().ok_or(DAMAGED)?,
            _ => return Err("a row holds a value Azure Double doesn't read"),
        };
        let end = body.checked_add(size).ok_or(DAMAGED)?;
        let bytes = payload.get(body..end).ok_or(DAMAGED)?;
        body = end;
        values.push(match serial {
            0 => Value::Null,
            8 => Value::Integer(0),
            9 => Value::Integer(1),
            1..=6 => Value::Integer(
                bytes
                    .iter()
                    .fold(i64::from(bytes[0].cast_signed() >> 7), |integer, &byte| {
                        integer << 8 | i64::from(byte)
                    }),
            ),
            _ if serial % 2 == 0 => Value::Blob(bytes),
            _ => Value::Text(bytes),
        });
    }
    Ok(values)
}

/// Reads a SQLite variable-length integer at `at`, and moves `at` past it.
fn read_varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0_u64;
    for index in 0..9 {
        let byte = *bytes.get(*at)?;
        *at += 1;
        if index == 8 {
            return Some(value << 8 | u64::from(byte));
        }
        value = value << 7 | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn a_written_database_reads_back_as_holding_only_the_root() {
        let file = database(HASH, &[0x30; 600]).expect("a database");
        assert_eq!(file.len(), 5 * PAGE_SIZE);
        assert_eq!(
            read(&file),
            Ok(Contents {
                certificates: vec![Certificate {
                    hash: HASH.to_owned(),
                    der: vec![0x30; 600],
                    trusted: true,
                }],
                azure_double_root: Some(HASH.to_owned()),
            })
        );
    }

    #[test]
    fn a_certificate_with_other_trust_settings_reads_as_not_trusted() {
        let mut file = database(HASH, &[0x30; 600]).expect("a database");
        assert_eq!(file[4 * PAGE_SIZE - 4..4 * PAGE_SIZE], *TRUSTED);
        file[4 * PAGE_SIZE - 1] = 0x02;
        let contents = read(&file).expect("readable");
        assert_eq!(
            contents.certificates,
            [Certificate {
                hash: HASH.to_owned(),
                der: vec![0x30; 600],
                trusted: false,
            }]
        );
    }

    #[test]
    fn the_certificate_row_holds_the_hash_the_certificate_and_trusted() {
        let der = [0x30, 0x82, 0x01, 0x00];
        let file = database(HASH, &der).expect("a database");
        let rows = table_leaf(&file[3 * PAGE_SIZE..4 * PAGE_SIZE], 0).expect("one page");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            fields(rows[0].1),
            Ok(vec![
                Value::Text(HASH.as_bytes()),
                Value::Blob(&der),
                Value::Blob(&[0x0a, 0x02, 0x08, 0x03]),
            ])
        );
    }

    #[test]
    fn varints_round_trip_at_each_length() {
        for value in [0, 127, 128, 16_383, 16_384, 1 << 40, (1 << 56) - 1] {
            let mut bytes = Vec::new();
            varint(value, &mut bytes);
            let mut at = 0;
            assert_eq!(read_varint(&bytes, &mut at), Some(value));
            assert_eq!(at, bytes.len());
        }
    }

    #[test]
    fn integers_read_with_their_sign() {
        assert_eq!(
            fields(&[3, 1, 2, 0x7f, 0xff, 0xfe]),
            Ok(vec![Value::Integer(127), Value::Integer(-2)])
        );
    }

    #[test]
    fn other_files_and_layouts_are_refused() {
        let file = database(HASH, &[0x30; 10]).expect("a database");
        assert_eq!(read(b"not a database"), Err("it isn't a SQLite database"));
        let mut wal = file.clone();
        wal[18] = 2;
        assert_eq!(read(&wal), Err("it uses a write-ahead log"));
        let mut interior = file.clone();
        interior[3 * PAGE_SIZE] = 0x05;
        assert_eq!(read(&interior), Err("a table spans more than one page"));
        let mut other_schema = file.clone();
        let at = other_schema
            .windows(14)
            .position(|window| window == b"trust_settings")
            .expect("the certificates schema");
        other_schema[at] = b'T';
        assert_eq!(
            read(&other_schema),
            Err("it doesn't have the tables of a browser certificate database")
        );
        assert_eq!(
            read(&file[..2 * PAGE_SIZE]),
            Err("a table starts past the end of the file")
        );
    }

    #[test]
    fn a_table_page_number_past_any_file_is_damaged() {
        let meta = record(&[
            Value::Text(b"table"),
            Value::Text(b"meta"),
            Value::Text(b"meta"),
            Value::Integer(2),
            Value::Text(META_SQL.as_bytes()),
        ]);
        let mut certificates = vec![0, 23, 37, 37, 6];
        varint(2 * CERTIFICATES_SQL.len() as u64 + 13, &mut certificates);
        certificates[0] = u8::try_from(certificates.len()).expect("a short header");
        certificates.extend_from_slice(b"tablecertificatescertificates");
        certificates.extend_from_slice(&((1_u64 << 48) + 1).to_be_bytes());
        certificates.extend_from_slice(CERTIFICATES_SQL.as_bytes());
        let mut file = header();
        // A page size of 65536, so that the page's offset overflows.
        file[16..18].copy_from_slice(&[0, 1]);
        file.extend(page(
            TABLE_LEAF,
            &[table_cell(1, &meta), table_cell(2, &certificates)],
            100,
        ));
        file.resize(65536, 0);
        assert_eq!(read(&file), Err("a table page is damaged"));
    }

    #[test]
    fn a_record_header_longer_than_its_record_is_damaged() {
        let mut payload = vec![0xff; 9];
        payload.push(0x01);
        assert_eq!(fields(&payload), Err("a row is damaged"));
    }
}
