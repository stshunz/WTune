//! Pruebas del `.qsf`: el reparto de los trozos, el Kabuki y la placa.
use super::*;

/// Arma un `.qsf` con el programa de Z80 que se le pase.
///
/// `clave` pone el trozo KEY (y con el, el cifrado Kabuki).
pub fn qsf_de(programa: &[u8], muestras: &[(usize, Vec<u8>)], clave: Option<(u32, u32, u16, u8)>, etiquetas: &str) -> Vec<u8> {
    let mut res: Vec<u8> = Vec::new();
    let trozo = |res: &mut Vec<u8>, tag: &[u8; 3], donde: u32, datos: &[u8]| {
        res.extend_from_slice(tag);
        res.extend_from_slice(&donde.to_le_bytes());
        res.extend_from_slice(&(datos.len() as u32).to_le_bytes());
        res.extend_from_slice(datos);
    };
    if let Some((k1, k2, dir, xor)) = clave {
        let mut d = Vec::new();
        d.extend_from_slice(&k1.to_be_bytes());
        d.extend_from_slice(&k2.to_be_bytes());
        d.extend_from_slice(&dir.to_be_bytes());
        d.push(xor);
        trozo(&mut res, b"KEY", 0, &d);
    }
    trozo(&mut res, b"Z80", 0, programa);
    for (donde, datos) in muestras {
        trozo(&mut res, b"SMP", *donde as u32, datos);
    }
    // El PSF: cabecera, la zona reservada con los trozos y un programa
    // vacio (en un QSF todo va en la zona reservada).
    let mut d: Vec<u8> = b"PSF\x41".to_vec();
    d.extend_from_slice(&(res.len() as u32).to_le_bytes());
    let cuerpo = crate::psf::pruebas::zlib(&[]);
    d.extend_from_slice(&(cuerpo.len() as u32).to_le_bytes());
    d.extend_from_slice(&crate::inflate::crc32(&cuerpo).to_le_bytes());
    d.extend_from_slice(&res);
    d.extend_from_slice(&cuerpo);
    if !etiquetas.is_empty() {
        d.extend_from_slice(b"[TAG]");
        d.extend_from_slice(etiquetas.as_bytes());
    }
    d
}

/// Un programa de Z80 que manda unas cuantas ordenes al QSound y se queda
/// parado.
fn programa_de_voz() -> Vec<u8> {
    let mut p: Vec<u8> = Vec::new();
    // Las ordenes: (registro, valor de 16 bits).
    for (reg, val) in crate::qsound::pruebas::voz(0, 0x2000, 0x3fff, 0x0120) {
        p.push(0x3E); // LD A,alto
        p.push((val >> 8) as u8);
        p.push(0x32); // LD (0xD000),A
        p.extend_from_slice(&[0x00, 0xD0]);
        p.push(0x3E); // LD A,bajo
        p.push(val as u8);
        p.push(0x32);
        p.extend_from_slice(&[0x01, 0xD0]);
        p.push(0x3E); // LD A,registro
        p.push(reg);
        p.push(0x32);
        p.extend_from_slice(&[0x02, 0xD0]);
    }
    p.push(0x76); // HALT
    p
}

#[test]
fn se_reconoce_y_se_lee_la_cabecera() {
    let d = qsf_de(&programa_de_voz(), &[], None, "title=Una cancion\ngame=Un juego\nlength=0:02\n");
    assert!(Qsf::es_qsf(&d));
    let c = Qsf::abrir(&d).unwrap();
    assert_eq!(c.ficha().titulo, "Una cancion");
    assert_eq!(c.ficha().juego, "Un juego");
    assert_eq!(c.ficha().sistema, "Capcom CPS2");
    assert!(c.ficha().formato.contains("Q-Sound"), "{}", c.ficha().formato);
    assert_eq!(c.ficha().muestras, Some(2 * HZ as u64));
}

#[test]
fn un_psf_de_otra_consola_no_es_un_qsf() {
    let mut d = qsf_de(&[0x76], &[], None, "");
    d[3] = 0x01; // un PSF de PlayStation
    assert!(!Qsf::es_qsf(&d));
    assert!(Qsf::abrir(&d).is_err());
    assert!(!Qsf::es_qsf(b"no soy un psf"));
}

#[test]
fn sin_el_programa_del_z80_no_se_abre() {
    let d = qsf_de(&[], &[], None, "");
    match Qsf::abrir(&d) {
        Err(Fallo::Roto(e)) => assert!(e.contains("Z80"), "{e}"),
        Err(otro) => panic!("tendria que decir que le falta el programa: {otro:?}"),
        Ok(_) => panic!("no tendria que abrirse sin programa"),
    }
}

#[test]
fn un_trozo_cortado_se_dice_y_no_se_cae() {
    let d = qsf_de(&programa_de_voz(), &[], None, "");
    // Se le quita la cola a la zona reservada: el ultimo trozo queda corto.
    let reservado = u32::from_le_bytes([d[4], d[5], d[6], d[7]]) as usize;
    let mut roto = d.clone();
    roto[4..8].copy_from_slice(&((reservado - 5) as u32).to_le_bytes());
    roto.drain(16 + reservado - 5..16 + reservado);
    assert!(Qsf::abrir(&roto).is_err());
}

#[test]
fn el_z80_le_manda_las_ordenes_al_qsound() {
    // El programa pone una voz y la deja sonando: tiene que salir sonido.
    let rom = crate::qsound::pruebas::rom();
    let d = qsf_de(&programa_de_voz(), &[(0, rom)], None, "");
    let mut c = Qsf::abrir(&d).unwrap();
    let mut v = vec![0i16; HZ as usize]; // medio segundo en estereo
    let hechos = c.tocar(&mut v);
    assert_eq!(hechos, v.len() / 2);
    let pico = v.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0);
    assert!(pico > 300, "tendria que sonar algo y el pico es {pico}");
}

#[test]
fn el_banco_de_rom_se_conmuta() {
    // Se escribe el banco 1 y se lee de 0x8000: tiene que salir lo que hay
    // en 0xC000 de la ROM (0x8000 + 1*0x4000).
    let mut rom = vec![0u8; ROM_Z80];
    rom[0x8000] = 0x11;
    rom[0xC000] = 0x22;
    let mut m = Maquina {
        rom,
        ram: [0; 0x1000],
        ram2: [0; 0x1000],
        banco: 0,
        kabuki: false,
        qs: Qsound::nuevo(RELOJ_QSOUND),
        alto: 0,
        bajo: 0,
    };
    // Hasta que el programa no escribe el banco, el hueco de 0x8000 lee el
    // principio de la ROM, como en la placa.
    assert_eq!(m.leer(0x8000), 0x00);
    m.escribir(0xD003, 0);
    assert_eq!(m.leer(0x8000), 0x11, "el banco 0 es el que empieza en 0x8000");
    m.escribir(0xD003, 1);
    assert_eq!(m.leer(0x8000), 0x22);
    // El banco 15 se sale de la ROM, asi que vuelve al principio.
    m.escribir(0xD003, 15);
    assert_eq!(m.banco, 0);
    // La RAM y la segunda RAM son sitios distintos.
    m.escribir(0xC500, 0xAA);
    m.escribir(0xF500, 0xBB);
    assert_eq!(m.leer(0xC500), 0xAA);
    assert_eq!(m.leer(0xF500), 0xBB);
    // Y el chip siempre dice que esta listo.
    assert_eq!(m.leer(0xD007), 0x80);
}

/// El cifrado, que es el descifrado al reves: sirve para comprobar que el
/// baile de bits se deshace igual que se hizo.
fn cifra_byte(v: u8, clave1: u32, clave2: u32, xor: u8, sel: u16) -> u8 {
    let bajo = sel as u8;
    let alto = (sel >> 8) as u8;
    let desgira = |x: u8| (x >> 1) | ((x & 1) << 7);
    // Los bailes son su propio inverso (cambian pares de bits), asi que solo
    // hay que deshacerlos en orden contrario.
    let mut v = baile1(v, (clave2 >> 16) as u16, alto);
    v = desgira(v);
    v = baile2(v, clave2 as u16, alto);
    v = desgira(v);
    v ^= xor;
    v = baile2(v, (clave1 >> 16) as u16, bajo);
    v = desgira(v);
    baile1(v, clave1 as u16, bajo)
}

#[test]
fn el_kabuki_deshace_lo_que_cifra() {
    let (k1, k2, xor) = (0x1234_5678u32, 0x9ABC_DEF0u32, 0x5Au8);
    for sel in [0u16, 1, 0x1FC0, 0x8001, 0xFFFF] {
        for v in [0u8, 1, 0x5A, 0x7F, 0x80, 0xFF, 0xA5] {
            let cifrado = cifra_byte(v, k1, k2, xor, sel);
            assert_eq!(descifra_byte(cifrado, k1, k2, xor, sel), v, "sel {sel:#x}, valor {v:#x}");
        }
    }
}

#[test]
fn con_clave_el_programa_sale_de_la_otra_memoria() {
    let (k1, k2, dir, xor) = (0x1234_5678u32, 0x9ABC_DEF0u32, 0x1357u16, 0x5Au8);
    // Se cifra un programa con la clave y se mete en el fichero: al abrirlo
    // tiene que quedar descifrado y correr igual que sin cifrar.
    let claro = programa_de_voz();
    let cifrado: Vec<u8> = claro
        .iter()
        .enumerate()
        .map(|(a, v)| cifra_byte(*v, k1, k2, xor, (a as u16).wrapping_add(dir)))
        .collect();
    let rom = crate::qsound::pruebas::rom();
    let d = qsf_de(&cifrado, &[(0, rom.clone())], Some((k1, k2, dir, xor)), "");
    let c = Qsf::abrir(&d).unwrap();
    assert_eq!(c.ficha().sistema, "Capcom CPS1.5");
    assert!(c.ficha().formato.contains("cifrado"), "{}", c.ficha().formato);
    // Las instrucciones descifradas estan en la mitad de arriba de la ROM.
    assert_eq!(&c.m.rom[0x40000..0x40000 + claro.len()], &claro[..]);
    // Y suena lo mismo que sin cifrar.
    let mut a = Qsf::abrir(&d).unwrap();
    let mut b = Qsf::abrir(&qsf_de(&claro, &[(0, rom)], None, "")).unwrap();
    let (mut va, mut vb) = (vec![0i16; 20000], vec![0i16; 20000]);
    a.tocar(&mut va);
    b.tocar(&mut vb);
    assert_eq!(va, vb, "el cifrado y el claro tienen que sonar igual");
}

#[test]
fn se_reinicia_y_vuelve_a_sonar_lo_mismo() {
    let rom = crate::qsound::pruebas::rom();
    let d = qsf_de(&programa_de_voz(), &[(0, rom)], None, "");
    let mut c = Qsf::abrir(&d).unwrap();
    let mut a = vec![0i16; 8000];
    c.tocar(&mut a);
    c.reiniciar();
    let mut b = vec![0i16; 8000];
    c.tocar(&mut b);
    assert_eq!(a, b);
}

#[test]
fn se_para_cuando_se_acaba_lo_que_dura() {
    let rom = crate::qsound::pruebas::rom();
    let d = qsf_de(&programa_de_voz(), &[(0, rom)], None, "length=0:00.100\n");
    let mut c = Qsf::abrir(&d).unwrap();
    let esperado = (HZ as u64) / 10;
    assert_eq!(c.ficha().muestras, Some(esperado));
    let mut v = vec![0i16; HZ as usize];
    let hechos = c.tocar(&mut v) as u64;
    assert_eq!(hechos, esperado);
    // Y despues ya no da nada hasta que se le dice que vuelva a empezar.
    assert_eq!(c.tocar(&mut v), 0);
    assert!(c.al_bucle());
    assert!(c.tocar(&mut v) > 0);
}
