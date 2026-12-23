use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct WavInfo {
    pub audio_format: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub data_bytes: u32,
    pub duration_seconds: f64,
}

/// Parses a RIFF/WAV file header and locates the `data` chunk to compute exact duration.
pub fn inspect_wav(path: &Path) -> io::Result<WavInfo> {
    let mut file = File::open(path)?;
    let mut riff_header = [0u8; 12];
    file.read_exact(&mut riff_header)?;

    if &riff_header[0..4] != b"RIFF" || &riff_header[8..12] != b"WAVE" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a valid RIFF/WAVE file", path.display()),
        ));
    }

    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut found_fmt = false;
    let mut data_bytes = None;

    loop {
        let mut chunk_hdr = [0u8; 8];
        match file.read_exact(&mut chunk_hdr) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }

        let chunk_id = &chunk_hdr[0..4];
        let chunk_size =
            u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]);

        if chunk_id == b"fmt " {
            if chunk_size < 16 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "WAV fmt chunk smaller than 16 bytes",
                ));
            }
            let mut fmt_buf = vec![0u8; chunk_size as usize];
            file.read_exact(&mut fmt_buf)?;
            audio_format = u16::from_le_bytes([fmt_buf[0], fmt_buf[1]]);
            channels = u16::from_le_bytes([fmt_buf[2], fmt_buf[3]]);
            sample_rate = u32::from_le_bytes([fmt_buf[4], fmt_buf[5], fmt_buf[6], fmt_buf[7]]);
            bits_per_sample = u16::from_le_bytes([fmt_buf[14], fmt_buf[15]]);
            found_fmt = true;
        } else if chunk_id == b"data" {
            data_bytes = Some(chunk_size);
            break;
        } else {
            // Skip unknown chunks (and pad byte if chunk_size is odd).
            let skip = (chunk_size as u64) + ((chunk_size as u64) & 1);
            io::copy(&mut Read::by_ref(&mut file).take(skip), &mut io::sink())?;
        }
    }

    if !found_fmt {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "WAV file missing fmt chunk",
        ));
    }

    let data_bytes = data_bytes
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "WAV file missing data chunk"))?;

    let bytes_per_second =
        (sample_rate as f64) * (channels as f64) * ((bits_per_sample as f64) / 8.0);
    let duration_seconds = if bytes_per_second > 0.0 {
        (data_bytes as f64) / bytes_per_second
    } else {
        0.0
    };

    Ok(WavInfo {
        audio_format,
        channels,
        sample_rate,
        bits_per_sample,
        data_bytes,
        duration_seconds,
    })
}

/// Concatenates one or more PCM WAV files with matching format into `output`.
pub fn concatenate_wavs(inputs: &[&Path], output: &Path) -> io::Result<()> {
    if inputs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot concatenate zero WAV files",
        ));
    }
    if inputs.len() == 1 {
        std::fs::copy(inputs[0], output)?;
        return Ok(());
    }

    let first = inspect_wav(inputs[0])?;
    let mut out = File::create(output)?;
    let byte_rate =
        first.sample_rate * u32::from(first.channels) * u32::from(first.bits_per_sample / 8);
    let block_align = first.channels * (first.bits_per_sample / 8);

    // Write placeholder 44-byte RIFF/WAVE header; sizes will be patched after copying PCM data.
    out.write_all(b"RIFF")?;
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(b"WAVE")?;
    out.write_all(b"fmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&first.audio_format.to_le_bytes())?;
    out.write_all(&first.channels.to_le_bytes())?;
    out.write_all(&first.sample_rate.to_le_bytes())?;
    out.write_all(&byte_rate.to_le_bytes())?;
    out.write_all(&block_align.to_le_bytes())?;
    out.write_all(&first.bits_per_sample.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&0u32.to_le_bytes())?;

    let mut total_data_bytes: u64 = 0;
    for path in inputs {
        let info = inspect_wav(path)?;
        if info.sample_rate != first.sample_rate
            || info.channels != first.channels
            || info.bits_per_sample != first.bits_per_sample
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("WAV format mismatch in {}", path.display()),
            ));
        }

        let mut f = File::open(path)?;
        seek_to_data_chunk(&mut f)?;
        let mut limited = f.take(u64::from(info.data_bytes));
        let copied = io::copy(&mut limited, &mut out)?;
        total_data_bytes += copied;
    }

    let data_u32 = u32::try_from(total_data_bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "concatenated WAV exceeds 4 GiB RIFF limit",
        )
    })?;
    let riff_u32 = 36u32.saturating_add(data_u32);

    out.seek(SeekFrom::Start(4))?;
    out.write_all(&riff_u32.to_le_bytes())?;
    out.seek(SeekFrom::Start(40))?;
    out.write_all(&data_u32.to_le_bytes())?;
    out.flush()?;
    Ok(())
}

fn seek_to_data_chunk(file: &mut File) -> io::Result<()> {
    let mut riff = [0u8; 12];
    file.read_exact(&mut riff)?;
    loop {
        let mut hdr = [0u8; 8];
        file.read_exact(&mut hdr)?;
        let size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        if &hdr[0..4] == b"data" {
            return Ok(());
        }
        let skip = i64::from(size) + i64::from(size & 1);
        file.seek(SeekFrom::Current(skip))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_synthetic_pcm_wav() {
        let dir = std::env::temp_dir();
        let path = dir.join("mom_wav_unit_test.wav");
        let mut f = File::create(&path).unwrap();

        let sample_rate: u32 = 16_000;
        let channels: u16 = 1;
        let bits: u16 = 16;
        let data_bytes: u32 = 32_000; // 1.0 second of 16kHz mono S16LE
        let byte_rate = sample_rate * (channels as u32) * ((bits / 8) as u32);
        let block_align = channels * (bits / 8);
        let riff_size = 36 + data_bytes;

        f.write_all(b"RIFF").unwrap();
        f.write_all(&riff_size.to_le_bytes()).unwrap();
        f.write_all(b"WAVE").unwrap();
        f.write_all(b"fmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&channels.to_le_bytes()).unwrap();
        f.write_all(&sample_rate.to_le_bytes()).unwrap();
        f.write_all(&byte_rate.to_le_bytes()).unwrap();
        f.write_all(&block_align.to_le_bytes()).unwrap();
        f.write_all(&bits.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_bytes.to_le_bytes()).unwrap();
        f.write_all(&vec![0u8; data_bytes as usize]).unwrap();
        drop(f);

        let info = inspect_wav(&path).unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(info.audio_format, 1);
        assert_eq!(info.channels, 1);
        assert_eq!(info.sample_rate, 16_000);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!(info.data_bytes, 32_000);
        assert!((info.duration_seconds - 1.0).abs() < 1e-6);
    }

    #[test]
    fn concatenates_multiple_pcm_wavs() {
        let dir = std::env::temp_dir().join("mom_wav_concat_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let write_half_sec = |p: &Path| {
            let mut f = File::create(p).unwrap();
            let data_bytes: u32 = 16_000; // 0.5s at 16kHz mono S16LE
            f.write_all(b"RIFF").unwrap();
            f.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
            f.write_all(b"WAVEfmt ").unwrap();
            f.write_all(&16u32.to_le_bytes()).unwrap();
            f.write_all(&1u16.to_le_bytes()).unwrap();
            f.write_all(&1u16.to_le_bytes()).unwrap();
            f.write_all(&16_000u32.to_le_bytes()).unwrap();
            f.write_all(&32_000u32.to_le_bytes()).unwrap();
            f.write_all(&2u16.to_le_bytes()).unwrap();
            f.write_all(&16u16.to_le_bytes()).unwrap();
            f.write_all(b"data").unwrap();
            f.write_all(&data_bytes.to_le_bytes()).unwrap();
            f.write_all(&vec![0u8; data_bytes as usize]).unwrap();
        };

        let p1 = dir.join("seg1.wav");
        let p2 = dir.join("seg2.wav");
        let out = dir.join("merged.wav");
        write_half_sec(&p1);
        write_half_sec(&p2);

        concatenate_wavs(&[&p1, &p2], &out).unwrap();
        let merged = inspect_wav(&out).unwrap();
        assert_eq!(merged.data_bytes, 32_000);
        assert!((merged.duration_seconds - 1.0).abs() < 1e-6);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
