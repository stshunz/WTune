//! Listas locales. Las rutas relativas parten siempre de la carpeta de la lista.
use super::*;
use std::fs::File;
use std::io::{self, Read, Write};
pub fn is_list(p: &Path) -> bool {
    p.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("m3u") || s.eq_ignore_ascii_case("m3u8"))
}
fn local(s: &str) -> Option<PathBuf> {
    if let Some(raw) = s.strip_prefix("file://") {
        let raw = raw
            .strip_prefix("localhost/")
            .map(|v| format!("/{v}"))
            .unwrap_or_else(|| raw.into());
        if !raw.starts_with('/') {
            return None;
        }
        let mut b = Vec::new();
        let mut i = 0;
        while i < raw.len() {
            if raw.as_bytes()[i] == b'%' {
                b.push(u8::from_str_radix(raw.get(i + 1..i + 3)?, 16).ok()?);
                i += 3;
            } else {
                b.push(raw.as_bytes()[i]);
                i += 1;
            }
        }
        return Some(String::from_utf8(b).ok()?.into());
    }
    if s.contains("://") {
        return None;
    }
    Some(PathBuf::from(s))
}
fn alternativa_vgm(path: &Path) -> Option<PathBuf> {
    let ext = path.extension()?.to_str()?;
    let choices = if ext.eq_ignore_ascii_case("vgm") {
        ["vgm", "VGM", "vgz", "VGZ"]
    } else if ext.eq_ignore_ascii_case("vgz") {
        ["vgz", "VGZ", "vgm", "VGM"]
    } else {
        return None;
    };
    choices.into_iter().map(|e| path.with_extension(e)).find(|p| p.is_file())
}

pub struct Source {
    pub path: PathBuf,
    pub sub: Option<u32>,
    pub title: Option<String>,
}
pub fn read(p: &Path) -> io::Result<Vec<Source>> {
    let mut bytes = Vec::new();
    File::open(p)?.take(8_388_609).read_to_end(&mut bytes)?;
    if bytes.len() > 8_388_608 {
        return Err(io::Error::other("M3U > 8 MiB"));
    }
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| e.as_bytes().iter().map(|&x| x as char).collect());
    let base = p.parent().unwrap_or(Path::new("."));
    let (mut title, mut sub) = (None, None);
    let mut out = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("#EXTINF:") {
            title = v
                .split_once(',')
                .map(|(_, s)| s.trim().chars().take(512).collect::<String>())
                .filter(|s| !s.is_empty());
            continue;
        }
        if let Some(v) = line.strip_prefix("#WTUNE-SUB:") {
            sub = v.parse::<u32>().ok().and_then(|i| i.checked_sub(1));
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (title, sub) = (title.take(), sub.take());
        let Some(raw) = local(line) else { continue };
        let mut path = base.join(&raw);
        if !path.is_file() && line.contains('\\') {
            path = base.join(line.replace('\\', "/"))
        }
        // Algunas colecciones conservan la extensión anterior a la
        // compresión. Mantener la ruta exacta si existe y limitar la
        // búsqueda al mismo nombre y directorio.
        if !path.is_file() {
            if let Some(found) = alternativa_vgm(&path) {
                info!("m3u", "Se usa {} para {}", found.display(), path.display());
                path = found;
            }
        }
        if path.is_file() && es_musica(&path) && !is_list(&path) {
            out.push(Source { path, title, sub });
        } else {
            warn!("m3u", "Se omite {}", path.display());
        }
    }
    Ok(out)
}
fn relative(base: &Path, p: &Path) -> PathBuf {
    let mut dir = base;
    let mut rel = PathBuf::new();
    while !p.starts_with(dir) {
        let Some(parent) = dir.parent() else {
            return p.into();
        };
        dir = parent;
        rel.push("..");
    }
    rel.push(p.strip_prefix(dir).unwrap());
    rel
}
pub fn save(root: &Path, r: &Reproductor) -> io::Result<PathBuf> {
    let folder = root.join("Listas");
    std::fs::create_dir_all(&folder)?;
    let base = folder.canonicalize()?;
    let mut body = String::from("#EXTM3U\n");
    for (i, e) in r
        .lista
        .iter()
        .enumerate()
        .filter(|(_, e)| e.fallo.is_none())
    {
        let p = relative(&base, &e.ruta.canonicalize()?);
        let path = p
            .to_str()
            .ok_or_else(|| io::Error::other("Ruta no UTF-8"))?;
        if path.contains(['\n', '\r']) {
            return Err(io::Error::other("Ruta con salto de línea"));
        }
        body.push_str(&format!(
            "#EXTINF:{},{}\n",
            r.dura(i).map_or(-1, |s| s.round() as i64),
            e.nombre.replace(['\n', '\r'], " ")
        ));
        if let Some((track, _)) = e.sub {
            body.push_str(&format!("#WTUNE-SUB:{}\n", track + 1));
        }
        if path.starts_with('#') {
            body.push_str("./")
        }
        body.push_str(path);
        body.push('\n');
    }
    if body.len() > 8_388_608 {
        return Err(io::Error::other("M3U > 8 MiB"));
    }
    if body == "#EXTM3U\n" {
        return Err(io::Error::other("Lista vacía"));
    }
    for n in 1..=99999 {
        let p = folder.join(format!("WTune-{n:03}.m3u8"));
        match File::create_new(&p) {
            Ok(mut file) => {
                if let Err(e) = file
                    .write_all(body.as_bytes())
                    .and_then(|_| file.sync_all())
                {
                    let _ = std::fs::remove_file(&p);
                    return Err(e);
                }
                return Ok(p);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("Demasiadas listas"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vgm_y_vgz_en_listas_locales() {
        let root = std::env::temp_dir().join(format!("wtune-lista-{}",std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let list = root.join("disco.m3u8");
        for name in ["A.vgz", "B.VGM", "C.vgm", "C.vgz", "D.vgz"] {
            std::fs::write(root.join(name), b"").unwrap();
        }
        let text = "#EXTM3U\n#EXTINF:7,Inicio\n#WTUNE-SUB:2\nA.vgm\nB.vgz\nC.vgm\nD.mp3\nE.vgm\n";
        std::fs::write(&list, text).unwrap();
        let r = read(&list).unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].path, root.join("A.vgz"));
        assert_eq!(r[0].sub, Some(1));
        assert_eq!(r[0].title.as_deref(), Some("Inicio"));
        assert_eq!(r[1].path, root.join("B.VGM"));
        assert_eq!(r[2].path, root.join("C.vgm"));
        assert_eq!(std::fs::read_to_string(list).unwrap(), text);
        std::fs::remove_dir_all(root).unwrap();
    }
}
