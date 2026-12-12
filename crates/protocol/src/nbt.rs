use crate::codec::{ProtoError, ProtoReader, ProtoWriter};

pub const TAG_END: u8 = 0;
pub const TAG_BYTE: u8 = 1;
pub const TAG_SHORT: u8 = 2;
pub const TAG_INT: u8 = 3;
pub const TAG_LONG: u8 = 4;
pub const TAG_FLOAT: u8 = 5;
pub const TAG_DOUBLE: u8 = 6;
pub const TAG_STRING: u8 = 8;
pub const TAG_LIST: u8 = 9;
pub const TAG_COMPOUND: u8 = 10;

pub const MAX_NBT_DEPTH: usize = 32;

/// Bedrock Edition Network NBT value (ZigZag VarInt/VarLong + VarUInt32 string lengths).
#[derive(Debug, Clone, PartialEq)]
pub enum NbtTag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    List(Vec<NbtTag>),
    Compound(Vec<(String, NbtTag)>),
}

impl NbtTag {
    pub fn tag_id(&self) -> u8 {
        match self {
            Self::Byte(_) => TAG_BYTE,
            Self::Short(_) => TAG_SHORT,
            Self::Int(_) => TAG_INT,
            Self::Long(_) => TAG_LONG,
            Self::Float(_) => TAG_FLOAT,
            Self::Double(_) => TAG_DOUBLE,
            Self::String(_) => TAG_STRING,
            Self::List(_) => TAG_LIST,
            Self::Compound(_) => TAG_COMPOUND,
        }
    }

    pub fn encode_root_network(
        &self,
        root_name: &str,
        max_capacity: usize,
    ) -> Result<Vec<u8>, ProtoError> {
        let mut w = ProtoWriter::with_max_capacity(max_capacity);
        w.write_u8(self.tag_id())?;
        w.write_string(root_name)?;
        self.encode_payload(&mut w, 0)?;
        Ok(w.into_bytes())
    }

    pub fn decode_root_network(raw: &[u8]) -> Result<(String, Self), ProtoError> {
        let mut r = ProtoReader::new(raw);
        let tag_id = r.read_u8()?;
        let name = r.read_string(256)?;
        let tag = Self::decode_payload(&mut r, tag_id, 0)?;
        Ok((name, tag))
    }

    fn encode_payload(&self, w: &mut ProtoWriter, depth: usize) -> Result<(), ProtoError> {
        if depth > MAX_NBT_DEPTH {
            return Err(ProtoError::InvalidPacket(
                "NBT max nesting depth exceeded".to_string(),
            ));
        }
        match self {
            Self::Byte(v) => w.write_u8(*v as u8),
            Self::Short(v) => w.write_u16_le(*v as u16),
            Self::Int(v) => w.write_var_i32(*v),
            Self::Long(v) => w.write_var_i64(*v),
            Self::Float(v) => w.write_f32_le(*v),
            Self::Double(v) => w.write_bytes(&v.to_le_bytes()),
            Self::String(s) => w.write_string(s),
            Self::List(items) => {
                let elem_id = items.first().map_or(TAG_END, NbtTag::tag_id);
                w.write_u8(elem_id)?;
                w.write_var_i32(items.len() as i32)?;
                for item in items {
                    item.encode_payload(w, depth + 1)?;
                }
                Ok(())
            }
            Self::Compound(entries) => {
                for (k, v) in entries {
                    w.write_u8(v.tag_id())?;
                    w.write_string(k)?;
                    v.encode_payload(w, depth + 1)?;
                }
                w.write_u8(TAG_END)
            }
        }
    }

    fn decode_payload(
        r: &mut ProtoReader<'_>,
        tag_id: u8,
        depth: usize,
    ) -> Result<Self, ProtoError> {
        if depth > MAX_NBT_DEPTH {
            return Err(ProtoError::InvalidPacket(
                "NBT max nesting depth exceeded".to_string(),
            ));
        }
        match tag_id {
            TAG_BYTE => Ok(Self::Byte(r.read_u8()? as i8)),
            TAG_SHORT => Ok(Self::Short(r.read_u16_le()? as i16)),
            TAG_INT => Ok(Self::Int(r.read_var_i32()?)),
            TAG_LONG => Ok(Self::Long(r.read_var_i64()?)),
            TAG_FLOAT => Ok(Self::Float(r.read_f32_le()?)),
            TAG_DOUBLE => {
                let b = r.read_bytes(8)?;
                Ok(Self::Double(f64::from_le_bytes(b.try_into().unwrap())))
            }
            TAG_STRING => Ok(Self::String(r.read_string(16384)?)),
            TAG_LIST => {
                let elem_id = r.read_u8()?;
                let len = r.read_var_i32()?;
                if !(0..=4096).contains(&len) {
                    return Err(ProtoError::CapacityExceeded {
                        needed: len.max(0) as usize,
                        max: 4096,
                    });
                }
                let mut items = Vec::with_capacity(len as usize);
                for _ in 0..len {
                    items.push(Self::decode_payload(r, elem_id, depth + 1)?);
                }
                Ok(Self::List(items))
            }
            TAG_COMPOUND => {
                let mut entries = Vec::new();
                loop {
                    let child_id = r.read_u8()?;
                    if child_id == TAG_END {
                        break;
                    }
                    if entries.len() >= 1024 {
                        return Err(ProtoError::CapacityExceeded {
                            needed: entries.len() + 1,
                            max: 1024,
                        });
                    }
                    let key = r.read_string(256)?;
                    let val = Self::decode_payload(r, child_id, depth + 1)?;
                    entries.push((key, val));
                }
                Ok(Self::Compound(entries))
            }
            other => Err(ProtoError::InvalidPacket(format!(
                "unsupported NBT tag id {}",
                other
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_network_nbt_compound_and_list() {
        let root = NbtTag::Compound(vec![
            (
                "name".to_string(),
                NbtTag::String("minecraft:stone".to_string()),
            ),
            ("version".to_string(), NbtTag::Int(18163713)),
            ("solid".to_string(), NbtTag::Byte(1)),
            (
                "states".to_string(),
                NbtTag::Compound(vec![
                    ("hardness".to_string(), NbtTag::Float(1.5)),
                    (
                        "tags".to_string(),
                        NbtTag::List(vec![
                            NbtTag::String("stone".to_string()),
                            NbtTag::String("mineable".to_string()),
                        ]),
                    ),
                ]),
            ),
        ]);

        let raw = root.encode_root_network("", 2048).unwrap();
        let (name, decoded) = NbtTag::decode_root_network(&raw).unwrap();
        assert_eq!(name, "");
        assert_eq!(decoded, root);
    }

    #[test]
    fn rejects_excessive_nbt_nesting_depth() {
        let mut tag = NbtTag::Int(1);
        for _ in 0..(MAX_NBT_DEPTH + 4) {
            tag = NbtTag::Compound(vec![("a".to_string(), tag)]);
        }
        assert!(tag.encode_root_network("", 4096).is_err());
    }
}
