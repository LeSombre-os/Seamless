//! Lecture et écriture minimales des tags ID3v2.3 et ID3v2.4 (texte et pochette).

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::library::LibraryError;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Pochette extraite d'un tag ID3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverArt {
    /// Type MIME de l'image.
    pub mime: String,
    /// Octets de l'image.
    pub data: Vec<u8>,
}

/// Champs texte et pochette d'un tag ID3v2.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Id3Tag {
    /// Titre (TIT2).
    pub title: Option<String>,
    /// Artiste (TPE1).
    pub artist: Option<String>,
    /// Album (TALB).
    pub album: Option<String>,
    /// Pochette (APIC).
    pub cover: Option<CoverArt>,
}

/// Lit un éventuel tag ID3v2.3/2.4 en tête de fichier.
pub fn read_id3v2(path: &Path) -> Result<Option<Id3Tag>, LibraryError> {
    let mut file = File::open(path)?;
    let mut header = [0_u8; 10];
    match file.read_exact(&mut header) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    if &header[0..3] != b"ID3" {
        return Ok(None);
    }
    let version = header[3];
    if version != 3 && version != 4 {
        return Err(LibraryError::Format(format!(
            "version ID3v2 non prise en charge : 2.{version}"
        )));
    }
    let size = decode_synchsafe(&header[6..10])
        .ok_or_else(|| LibraryError::Format("taille ID3 invalide".into()))?;
    let mut body = vec![0_u8; size as usize];
    file.read_exact(&mut body)
        .map_err(|_| LibraryError::Format("tag ID3 tronqué".into()))?;
    Ok(Some(parse_tag(version, &body)))
}

/// Remplace le tag ID3v2 du fichier par un tag v2.4 UTF-8 sans toucher aux octets audio.
pub fn write_id3v2(path: &Path, tag: &Id3Tag) -> Result<(), LibraryError> {
    let audio_offset = existing_tag_len(path)?;
    let frames = build_frames(tag);
    let mut output = Vec::new();
    if !frames.is_empty() {
        output.extend_from_slice(b"ID3");
        output.push(4);
        output.push(0);
        output.push(0);
        let size = u32::try_from(frames.len())
            .map_err(|_| LibraryError::Format("tag ID3 trop volumineux".into()))?;
        output.extend_from_slice(&encode_synchsafe(size)?);
        output.extend_from_slice(&frames);
    }

    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "track".into());
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = directory.join(format!(
        ".{file_name}.{}-{sequence}-{nanos}.tmp",
        std::process::id()
    ));
    let result = (|| -> Result<(), LibraryError> {
        {
            let mut source = File::open(path)?;
            source.seek(SeekFrom::Start(audio_offset))?;
            let mut destination = File::create(&temporary)?;
            destination.write_all(&output)?;
            io::copy(&mut source, &mut destination)?;
            destination.flush()?;
        }
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn existing_tag_len(path: &Path) -> Result<u64, LibraryError> {
    let mut file = File::open(path)?;
    let mut header = [0_u8; 10];
    match file.read_exact(&mut header) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
        Err(error) => return Err(error.into()),
    }
    if &header[0..3] != b"ID3" {
        return Ok(0);
    }
    let size = decode_synchsafe(&header[6..10])
        .ok_or_else(|| LibraryError::Format("taille ID3 invalide".into()))?;
    let mut total = 10 + u64::from(size);
    if header[3] == 4 && (header[5] & 0x10) != 0 {
        total += 10;
    }
    Ok(total)
}

fn parse_tag(version: u8, body: &[u8]) -> Id3Tag {
    let mut tag = Id3Tag::default();
    let mut position = 0_usize;
    while position + 10 <= body.len() {
        if body[position] == 0 {
            break;
        }
        let id = &body[position..position + 4];
        let size_bytes = &body[position + 4..position + 8];
        let flags = &body[position + 8..position + 10];
        let frame_size = if version == 4 {
            decode_synchsafe(size_bytes).or_else(|| {
                let fallback = u32::from_be_bytes([
                    size_bytes[0],
                    size_bytes[1],
                    size_bytes[2],
                    size_bytes[3],
                ]);
                (usize::try_from(fallback).ok()? <= body.len() - position - 10).then_some(fallback)
            })
        } else {
            Some(u32::from_be_bytes([
                size_bytes[0],
                size_bytes[1],
                size_bytes[2],
                size_bytes[3],
            ]))
        };
        let Some(frame_size) = frame_size else {
            break;
        };
        let frame_size = frame_size as usize;
        let start = position + 10;
        let Some(end) = start
            .checked_add(frame_size)
            .filter(|end| *end <= body.len())
        else {
            break;
        };
        position = end;
        if frame_size == 0 || !id.iter().all(|byte| byte.is_ascii_alphanumeric()) {
            continue;
        }
        let compressed_or_encrypted = if version == 4 {
            flags[1] & 0x0C != 0
        } else {
            flags[1] & 0xC0 != 0
        };
        if compressed_or_encrypted {
            continue;
        }
        let payload = &body[start..end];
        match id {
            b"TIT2" => tag.title = decode_text_frame(payload),
            b"TPE1" => tag.artist = decode_text_frame(payload),
            b"TALB" => tag.album = decode_text_frame(payload),
            b"APIC" => {
                if let Some(cover) = decode_apic(payload) {
                    tag.cover = Some(cover);
                }
            }
            _ => {}
        }
    }
    tag
}

fn decode_text_frame(payload: &[u8]) -> Option<String> {
    let (encoding, data) = payload.split_first()?;
    let decoded = match encoding {
        0 => data
            .iter()
            .map(|byte| char::from(*byte))
            .collect::<String>(),
        1 => decode_utf16_bom(data),
        2 => decode_utf16(data, false),
        3 => String::from_utf8_lossy(data).into_owned(),
        _ => return None,
    };
    let cleaned = decoded.trim_matches('\0').trim().to_string();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn decode_utf16_bom(data: &[u8]) -> String {
    if data.starts_with(&[0xFF, 0xFE]) {
        decode_utf16(&data[2..], true)
    } else if data.starts_with(&[0xFE, 0xFF]) {
        decode_utf16(&data[2..], false)
    } else {
        decode_utf16(data, false)
    }
}

fn decode_utf16(data: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes(*pair)
            } else {
                u16::from_be_bytes(*pair)
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

fn decode_apic(payload: &[u8]) -> Option<CoverArt> {
    let (encoding, rest) = payload.split_first()?;
    let mime_end = rest.iter().position(|byte| *byte == 0)?;
    let mime = String::from_utf8_lossy(&rest[..mime_end]).into_owned();
    let after_mime = rest.get(mime_end + 2..)?;
    let data_start = if *encoding == 0 || *encoding == 3 {
        after_mime.iter().position(|byte| *byte == 0)? + 1
    } else {
        let mut index = 0;
        loop {
            if index + 1 >= after_mime.len() {
                return None;
            }
            if after_mime[index] == 0 && after_mime[index + 1] == 0 {
                break index + 2;
            }
            index += 2;
        }
    };
    let data = after_mime.get(data_start..)?.to_vec();
    (!data.is_empty()).then_some(CoverArt { mime, data })
}

fn build_frames(tag: &Id3Tag) -> Vec<u8> {
    let mut frames = Vec::new();
    for (id, value) in [
        (b"TIT2", tag.title.as_deref()),
        (b"TPE1", tag.artist.as_deref()),
        (b"TALB", tag.album.as_deref()),
    ] {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            let mut payload = Vec::with_capacity(value.len() + 1);
            payload.push(3);
            payload.extend_from_slice(value.as_bytes());
            push_frame(&mut frames, id, &payload);
        }
    }
    if let Some(cover) = &tag.cover {
        if !cover.data.is_empty() {
            let mut payload = Vec::with_capacity(cover.mime.len() + cover.data.len() + 4);
            payload.push(3);
            payload.extend_from_slice(cover.mime.as_bytes());
            payload.push(0);
            payload.push(3);
            payload.push(0);
            payload.extend_from_slice(&cover.data);
            push_frame(&mut frames, b"APIC", &payload);
        }
    }
    frames
}

fn push_frame(frames: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
    let Ok(size) = u32::try_from(payload.len()) else {
        return;
    };
    let Ok(encoded_size) = encode_synchsafe(size) else {
        return;
    };
    frames.extend_from_slice(id);
    frames.extend_from_slice(&encoded_size);
    frames.extend_from_slice(&[0, 0]);
    frames.extend_from_slice(payload);
}

fn decode_synchsafe(bytes: &[u8]) -> Option<u32> {
    if bytes.len() != 4 || bytes.iter().any(|byte| byte & 0x80 != 0) {
        return None;
    }
    Some(
        (u32::from(bytes[0]) << 21)
            | (u32::from(bytes[1]) << 14)
            | (u32::from(bytes[2]) << 7)
            | u32::from(bytes[3]),
    )
}

fn encode_synchsafe(value: u32) -> Result<[u8; 4], LibraryError> {
    if value >= 0x1000_0000 {
        return Err(LibraryError::Format("taille ID3 hors limites".into()));
    }
    Ok([
        ((value >> 21) & 0x7F) as u8,
        ((value >> 14) & 0x7F) as u8,
        ((value >> 7) & 0x7F) as u8,
        (value & 0x7F) as u8,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        std::env::temp_dir().join(format!(
            "seamless-id3-{label}-{}-{nanos}.mp3",
            std::process::id()
        ))
    }

    fn frame_v3(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut frame = Vec::new();
        frame.extend_from_slice(id);
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn reads_v23_utf16_and_apic() {
        let path = temp_file("v23");
        let mut title = vec![0_u8];
        title.extend_from_slice(b"Titre");
        let mut artist = vec![1_u8, 0xFF, 0xFE];
        for unit in "Artiste".encode_utf16() {
            artist.extend_from_slice(&unit.to_le_bytes());
        }
        let mut album = vec![0_u8];
        album.extend_from_slice(b"Album");
        let mut apic = vec![0_u8];
        apic.extend_from_slice(b"image/png\0");
        apic.push(3);
        apic.push(0);
        apic.extend_from_slice(&[1, 2, 3, 4]);
        let mut frames = Vec::new();
        frames.extend(frame_v3(b"TIT2", &title));
        frames.extend(frame_v3(b"TPE1", &artist));
        frames.extend(frame_v3(b"TALB", &album));
        frames.extend(frame_v3(b"APIC", &apic));
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"ID3");
        bytes.extend_from_slice(&[3, 0, 0]);
        bytes.extend_from_slice(&encode_synchsafe(frames.len() as u32).unwrap());
        bytes.extend_from_slice(&frames);
        bytes.extend_from_slice(b"AUDIO");
        fs::write(&path, bytes).unwrap();

        let tag = read_id3v2(&path).unwrap().unwrap();
        assert_eq!(tag.title.as_deref(), Some("Titre"));
        assert_eq!(tag.artist.as_deref(), Some("Artiste"));
        assert_eq!(tag.album.as_deref(), Some("Album"));
        assert_eq!(
            tag.cover,
            Some(CoverArt {
                mime: "image/png".into(),
                data: vec![1, 2, 3, 4]
            })
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn writes_v24_utf8_and_preserves_audio() {
        let path = temp_file("v24");
        fs::write(&path, b"AUDIO-DATA").unwrap();
        let tag = Id3Tag {
            title: Some("Titre été".into()),
            artist: Some("Artiste".into()),
            album: None,
            cover: Some(CoverArt {
                mime: "image/jpeg".into(),
                data: vec![9, 8, 7],
            }),
        };
        write_id3v2(&path, &tag).unwrap();
        assert_eq!(read_id3v2(&path).unwrap(), Some(tag.clone()));
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"ID3\x04");
        assert!(bytes.ends_with(b"AUDIO-DATA"));

        let updated = Id3Tag {
            title: Some("Nouveau".into()),
            ..Id3Tag::default()
        };
        write_id3v2(&path, &updated).unwrap();
        assert_eq!(read_id3v2(&path).unwrap(), Some(updated));
        assert!(fs::read(&path).unwrap().ends_with(b"AUDIO-DATA"));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn ignores_files_without_tag() {
        let path = temp_file("plain");
        fs::write(&path, b"RIFF").unwrap();
        assert_eq!(read_id3v2(&path).unwrap(), None);
        let _ = fs::remove_file(&path);
    }
}
