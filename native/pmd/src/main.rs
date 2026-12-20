// SPDX-License-Identifier: AGPL-3.0-only
use pmd_core::{FileProvider, Player};
use std::io::{stdin, Read};
extern "C" {
    fn gate();
    fn send_audio(p: *const u8, n: usize);
}
struct Banks(Vec<(String, Vec<u8>)>);
impl FileProvider for Banks {
    fn get(&self, name: &str) -> Option<&[u8]> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, b)| b.as_slice())
    }
}
fn read(b: &mut impl Read) -> Vec<u8> {
    let mut size = [0; 4];
    b.read_exact(&mut size).unwrap();
    let len = u32::from_le_bytes(size) as usize;
    assert!(len <= 64 << 20);
    let mut data = vec![0; len];
    b.read_exact(&mut data).unwrap();
    data
}
fn main() {
    unsafe {
        gate();
    }
    let mut input = stdin().lock();
    let packet = read(&mut input);
    let mut b = packet.as_slice();
    let song = read(&mut b);
    let mut banks = Banks(Vec::new());
    while !b.is_empty() {
        assert!(banks.0.len() < 64);
        banks
            .0
            .push((String::from_utf8(read(&mut b)).unwrap(), read(&mut b)));
    }
    let mut p = Player::new(44100);
    p.load(&song, &banks).unwrap();
    let mut header = [0u8; 268];
    header[0] = 1;
    for (i, s) in [(12, &p.metadata().title), (140, &p.metadata().composer)] {
        if let Some(s) = s {
            let n = s.len().min(127);
            header[i..i + n].copy_from_slice(&s.as_bytes()[..n]);
        }
    }
    unsafe {
        send_audio(header.as_ptr(), 268);
    }
    let mut track = [0; 4];
    if input.read_exact(&mut track).is_err() {
        return;
    }
    let mut block = [0f32; 2048];
    while !p.playback_status().ended {
        p.render(&mut block);
        let pcm = block.map(|v| ((v * 32768.0) as i16).to_le());
        unsafe {
            send_audio(pcm.as_ptr().cast(), 4096);
        }
    }
}
