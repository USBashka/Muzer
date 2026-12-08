use anyhow::Result;
use rodio::{Decoder, Source};
use rusqlite::{params, Connection, OptionalExtension};
use rusty_chromaprint::{Configuration, Fingerprinter};
use std::{fs::File, io::Read, path::Path, time::Duration};

fn similar(a: &[u8], b: &[u8]) -> bool {
    if a.len().min(b.len()) < 4 * 72 {
        return false;
    }
    let unpack = |v: &[u8]| {
        v.chunks_exact(4)
            .map(|p| u32::from_le_bytes(p.try_into().unwrap()))
            .collect::<Vec<_>>()
    };
    let a = unpack(a);
    let b = unpack(b);
    if a.iter()
        .take(72)
        .collect::<std::collections::HashSet<_>>()
        .len()
        < 18
    {
        return false;
    }
    (-6i32..=6).any(|shift| {
        let pairs = a
            .iter()
            .skip(shift.max(0) as usize)
            .zip(b.iter().skip((-shift).max(0) as usize));
        let n = pairs.len();
        let diff: u32 = pairs.map(|(x, y)| (x ^ y).count_ones()).sum();
        diff as usize * 100 < n * 32 * 8
    })
}
fn recording(path: &Path, secs: f64) -> Result<(String, Vec<u8>)> {
    let mut dec = Decoder::try_from(File::open(path)?)?;
    let rate = dec.sample_rate();
    let ch = dec.channels();
    let mut pcm = blake3::Hasher::new();
    pcm.update(&rate.to_le_bytes());
    pcm.update(&ch.to_le_bytes());
    let mut result = Vec::new();
    let length = dec.total_duration().map_or(secs, |d| d.as_secs_f64());
    let short = length > 0. && length <= 65.;
    let starts = if short {
        vec![0.]
    } else {
        vec![length * 0.18, length * 0.64]
    };
    for start in starts {
        if start > 0. {
            dec.try_seek(Duration::from_secs_f64(start))
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        let cfg = Configuration::preset_test2();
        let mut fp = Fingerprinter::new(&cfg);
        fp.start(rate, u32::from(ch))?;
        let limit = if short {
            usize::MAX
        } else {
            rate as usize * ch as usize * 26
        };
        let mut samples = dec.by_ref().take(limit);
        loop {
            let buf: Vec<i16> = samples
                .by_ref()
                .take(8192)
                .map(|f| (f.clamp(-1., 1.) * 32767.).round() as i16)
                .collect();
            if buf.is_empty() {
                break;
            }
            fp.consume(&buf);
            if short {
                let bytes: Vec<_> = buf.iter().flat_map(|x| x.to_le_bytes()).collect();
                pcm.update(&bytes);
            }
        }
        fp.finish();
        result.extend(fp.fingerprint().iter().flat_map(|u| u.to_le_bytes()));
    }
    Ok((
        if short {
            pcm.finalize().to_hex().to_string()
        } else {
            String::new()
        },
        result,
    ))
}
pub fn index(db: &Connection, path: &str, stamp: &str, secs: f64) -> Result<()> {
    let mut f = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize().to_hex().to_string();
    let same = db
        .query_row(
            "SELECT grp,pcm,fp FROM identities WHERE digest=?1 AND path<>?2 LIMIT 1",
            params![digest, path],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            },
        )
        .optional()?;
    let (group, pcm, fp) = if let Some(row) = same {
        row
    } else {
        let (pcm, fp) = recording(Path::new(path), secs).unwrap_or_default();
        let mut grp = digest.clone();
        let mut q=db.prepare("SELECT grp,pcm,fp FROM identities WHERE secs BETWEEN ?1 AND ?2 AND path<>?3 ORDER BY grp")?;
        let mut rows = q.query(params![secs - 1.6, secs + 1.6, path])?;
        while let Some(r) = rows.next()? {
            let prior: String = r.get(1)?;
            if (!pcm.is_empty() && pcm == prior) || similar(&fp, &r.get::<_, Vec<u8>>(2)?) {
                grp = r.get(0)?;
                break;
            }
        }
        (grp, pcm, fp)
    };
    db.execute("INSERT OR REPLACE INTO identities(path,stamp,digest,pcm,fp,secs,grp) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![path,stamp,digest,pcm,fp,secs,group])?;
    Ok(())
}
