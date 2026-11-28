//! The model pack `crates/tools/src/mlpack.rs` writes: a header naming every tensor's place, then the data, each
//! tensor 256-byte aligned so it goes to a GPU buffer as it lies.

/// A tensor's place in the pack.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub dtype: String,
    pub dims: Vec<u64>,
    pub offset: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug)]
pub struct Header {
    pub tensors: Vec<Entry>,
    /// The `meta` object's text.
    pub meta: String,
    /// Where the data starts (the first tensor's offset).
    pub data_at: usize,
}

/// `(header length + 12)` from the file's first 12 bytes: what must be read before the header parses.
pub fn header_len(first: &[u8]) -> Result<usize, String> {
    if first.len() < 12 || &first[..4] != b"LLPK" {
        return Err("not a model pack (LLPK)".into());
    }
    let version = u32::from_le_bytes(first[4..8].try_into().unwrap());
    if version != 1 {
        return Err(format!("model pack version {version}, this reads 1"));
    }
    Ok(12 + u32::from_le_bytes(first[8..12].try_into().unwrap()) as usize)
}

// shortcut: reads only the header mlpack.rs writes (its fixed key order, no escapes), not any JSON; ML-04 takes
// serde_json once T-05 adds it here.
fn field<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let at = s.find(&format!("\"{key}\":"))? + key.len() + 3;
    let rest = &s[at..];
    let end = if let Some(quoted) = rest.strip_prefix('"') {
        return quoted.find('"').map(|e| &quoted[..e]);
    } else if rest.starts_with('[') {
        rest.find(']')? + 1
    } else {
        rest.find([',', '}']).unwrap_or(rest.len())
    };
    Some(&rest[..end])
}

/// A number in the meta object.
pub fn meta_num(meta: &str, key: &str) -> Option<f64> {
    field(meta, key)?.parse().ok()
}

/// A string in the meta object.
pub fn meta_str<'a>(meta: &'a str, key: &str) -> Option<&'a str> {
    field(meta, key)
}

/// The header of a pack whose first `header_len` bytes are `head`.
pub fn header(head: &[u8]) -> Result<Header, String> {
    let len = header_len(head)?;
    let text = std::str::from_utf8(head.get(12..len).ok_or("pack header cut short")?)
        .map_err(|e| e.to_string())?;
    let list_end = text.find("],\"meta\":").ok_or("pack header: no meta")?;
    let meta = text[list_end + 9..text.len() - 1].to_string();
    let mut tensors = vec![];
    for e in text[..list_end].split("},{") {
        let num = |k: &str| {
            field(e, k)
                .and_then(|v| v.parse::<usize>().ok())
                .ok_or(format!("pack header: {k} in {e}"))
        };
        let dims = field(e, "dims").ok_or("pack header: dims")?;
        tensors.push(Entry {
            name: field(e, "name").ok_or("pack header: name")?.to_string(),
            dtype: field(e, "dtype").ok_or("pack header: dtype")?.to_string(),
            dims: dims
                .trim_matches(['[', ']'])
                .split(',')
                .filter(|d| !d.is_empty())
                .map(|d| d.parse().unwrap_or(0))
                .collect(),
            offset: num("offset")?,
            bytes: num("bytes")?,
        });
    }
    let data_at = tensors.iter().map(|t| t.offset).min().unwrap_or(len);
    Ok(Header {
        tensors,
        meta,
        data_at,
    })
}

impl Header {
    pub fn get(&self, name: &str) -> Result<&Entry, String> {
        self.tensors
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| format!("pack: no tensor {name}"))
    }
}

/// A whole pack in memory (native tests, the CPU path).
pub struct Pack {
    pub header: Header,
    pub bytes: Vec<u8>,
}

impl Pack {
    pub fn read(bytes: Vec<u8>) -> Result<Pack, String> {
        Ok(Pack {
            header: header(&bytes)?,
            bytes,
        })
    }

    pub fn u8(&self, name: &str) -> Result<&[u8], String> {
        let e = self.header.get(name)?;
        self.bytes
            .get(e.offset..e.offset + e.bytes)
            .ok_or_else(|| format!("pack: {name} past the end"))
    }

    pub fn f32(&self, name: &str) -> Result<&[f32], String> {
        let b = self.u8(name)?;
        // SAFETY: f32 has no invalid bit patterns; the prefix check below refuses a misaligned slice.
        let (pre, mid, _) = unsafe { b.align_to::<f32>() };
        if !pre.is_empty() {
            return Err(format!("pack: {name} not 4-byte aligned in memory"));
        }
        Ok(mid)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_a_header_as_mlpack_writes_it() {
        let text = r#"{"tensors":[{"name":"a.q","dtype":"u8","dims":[3,4],"offset":256,"bytes":12},{"name":"b","dtype":"f32","dims":[2],"offset":512,"bytes":8}],"meta":{"kind":"lfm2","hidden":1024,"layers":"cca"}}"#;
        let mut file = b"LLPK".to_vec();
        file.extend_from_slice(&1u32.to_le_bytes());
        file.extend_from_slice(&(text.len() as u32).to_le_bytes());
        file.extend_from_slice(text.as_bytes());
        let h = super::header(&file).unwrap();
        assert_eq!(h.tensors.len(), 2);
        assert_eq!(h.get("a.q").unwrap().dims, vec![3, 4]);
        assert_eq!(h.get("b").unwrap().offset, 512);
        assert_eq!(h.data_at, 256);
        assert_eq!(super::meta_num(&h.meta, "hidden"), Some(1024.0));
        assert_eq!(super::meta_str(&h.meta, "layers"), Some("cca"));
    }
}
