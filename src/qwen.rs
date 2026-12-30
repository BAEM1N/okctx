//! Use ONNX external-data offsets for the pinned Qwen3 0.6B CPU graph.
//!
//! The installer verifies the complete model. On a cold open this reader skips
//! the 197 large UINT8 payloads and retains the graph, small tensors, floats
//! and offsets in memory. ORT can then read those bytes from the original file.
//! No converted model or writable model directory is needed.
//!
//! Schema: https://onnx.ai/onnx/repo-docs/ExternalData.html and onnx.proto.
//! Only accept the exact resulting graph. The digest covers all metadata,
//! including each location, offset and length, but not the skipped weights.
//! A different layout or unsupported runtime takes the regular file path.
use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::path::Path;

use ort::session::{Session, builder::SessionBuilder};

const FILE: &str = "model_quantized.onnx";
const SIZE: u64 = 613_527_631;
const GRAPH: usize = 17_830_359;
const DIGEST: &str = "79f2e64a12360273869220a093e2f6ceba693eb9244d6c4123a1cc5f2dfae0f3";

#[derive(Clone, Copy, PartialEq)]
enum Message {
    Model,
    Graph,
    Tensor,
}

fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn bytes(out: &mut Vec<u8>, tag: u64, body: &[u8]) {
    varint(out, tag);
    varint(out, body.len() as u64);
    out.extend_from_slice(body);
}

fn external(out: &mut Vec<u8>, offset: u64, len: u64) {
    let start = offset.to_string();
    let size = len.to_string();
    for (key, value) in [("location", FILE), ("offset", &start), ("length", &size)] {
        let mut entry = Vec::new();
        bytes(&mut entry, 10, key.as_bytes());
        bytes(&mut entry, 18, value.as_bytes());
        bytes(out, 106, &entry); // TensorProto.external_data = 13
    }
    out.extend_from_slice(&[112, 1]); // TensorProto.data_location = EXTERNAL
}

struct Reader<R> {
    file: R,
    pos: u64,
    fields: u32,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl<R: Read + Seek> Reader<R> {
    fn number(&mut self) -> io::Result<u64> {
        let mut n = 0;
        // This model has no field or varint value wider than 32 bits.
        for shift in (0..35).step_by(7) {
            let mut b = [0];
            self.file.read_exact(&mut b)?;
            self.pos += 1;
            n |= u64::from(b[0] & 127) << shift;
            if b[0] < 128 && n <= u64::from(u32::MAX) {
                return Ok(n);
            }
        }
        Err(invalid())
    }

    fn message(&mut self, kind: Message, end: u64) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut uint8 = false;
        while self.pos < end {
            self.fields = self.fields.checked_sub(1).ok_or_else(invalid)?;
            let tag = self.number()?;
            let value = self.number()?;
            if self.pos > end || tag < 8 || out.len() > GRAPH {
                return Err(invalid());
            }
            // Wire types used by the pinned ModelProto, GraphProto and
            // TensorProto. Nested nodes and attribute messages stay opaque.
            match tag & 7 {
                0 => {
                    if kind == Message::Tensor && tag == 16 {
                        uint8 = value == 2;
                    }
                    varint(&mut out, tag);
                    varint(&mut out, value);
                }
                2 if value <= end - self.pos => {
                    let next = self.pos + value;
                    match (kind, tag) {
                        (Message::Model, 58) => {
                            bytes(&mut out, tag, &self.message(Message::Graph, next)?)
                        }
                        (Message::Graph, 42) => {
                            bytes(&mut out, tag, &self.message(Message::Tensor, next)?)
                        }
                        (Message::Tensor, 74) if uint8 && value >= 1 << 20 => {
                            external(&mut out, self.pos, value);
                            self.file.seek_relative(value as i64)?;
                            self.pos = next;
                        }
                        _ => {
                            varint(&mut out, tag);
                            varint(&mut out, value);
                            let start = out.len();
                            let size = start
                                .checked_add(value as usize)
                                .filter(|&s| s <= GRAPH)
                                .ok_or_else(invalid)?;
                            out.resize(size, 0);
                            self.file.read_exact(&mut out[start..])?;
                            self.pos = next;
                        }
                    }
                }
                _ => return Err(invalid()),
            }
        }
        if out.len() > GRAPH {
            return Err(invalid());
        }
        Ok(out)
    }
}

fn graph(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() != SIZE {
        return None;
    }
    let mut reader = Reader {
        file: BufReader::new(file),
        pos: 0,
        fields: 32768,
    };
    let bytes = reader.message(Message::Model, SIZE).ok()?;
    (bytes.len() == GRAPH && blake3::hash(&bytes).to_hex().as_str() == DIGEST).then_some(bytes)
}

pub(super) fn open(builder: &SessionBuilder, folder: &Path) -> Option<Session> {
    let src = folder.join(FILE);
    if src.is_symlink() {
        return None;
    }
    let data = graph(&src)?;
    let folder = folder.canonicalize().ok()?;
    builder
        .clone()
        .with_config_entry(
            "session.model_external_initializers_file_folder_path",
            folder.to_str()?,
        )
        .ok()?
        .commit_from_memory(&data)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn project(data: &[u8], kind: Message) -> io::Result<Vec<u8>> {
        Reader {
            file: Cursor::new(data),
            pos: 0,
            fields: 64,
        }
        .message(kind, data.len() as u64)
    }

    #[test]
    fn only_uint8_raw_weights_get_relative_offsets() {
        let mut tensor = vec![16, 2];
        bytes(&mut tensor, 74, &vec![9; 1 << 20]);
        let mut graph = Vec::new();
        bytes(&mut graph, 42, &tensor);
        let mut model = vec![8, 9];
        bytes(&mut model, 58, &graph);
        let offset = model.len() - (1 << 20);
        let projected = project(&model, Message::Model).unwrap();
        let mut short = vec![16, 2];
        external(&mut short, offset as u64, 1 << 20);
        let mut body = Vec::new();
        bytes(&mut body, 42, &short);
        let mut expected = vec![8, 9];
        bytes(&mut expected, 58, &body);
        assert_eq!(projected, expected);
        tensor[1] = 1;
        assert_eq!(project(&tensor, Message::Tensor).unwrap(), tensor);
    }

    #[test]
    fn reject_truncation_unknown_wire_type_and_bad_lengths() {
        for data in [
            &[8][..],
            &[0x80; 6],
            &[13, 1],
            &[58, 3, 42, 5, 1],
            &[8, 1, 18, 255, 255, 255, 255, 16],
            &[16, 2, 74, 128, 128, 64],
        ] {
            assert!(project(data, Message::Model).is_err());
        }
        let tiny = [16, 2, 74, 1, 1];
        assert_eq!(project(&tiny, Message::Tensor).unwrap(), tiny);
    }
}
