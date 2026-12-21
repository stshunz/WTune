//! El YM2151 (OPM): el FM de las placas arcade de finales de los ochenta
//! (Sega, Capcom, Konami, Atari...) y del Sharp X68000. Ocho canales de
//! cuatro operadores, con ocho maneras de conectarlos, un LFO con cuatro
//! formas de onda que hace vibrato y tremolo, y ruido en el ultimo operador
//! del canal 8.
//!
//! Esta hecho siguiendo, paso por paso, el de MAME (de Jarek Burczynski),
//! que es el que usan libvgm y ZXTune: las mismas cuentas con enteros, el
//! mismo orden y sus tablas. Las de incrementos de fase y la onda de ruido
//! del LFO son medidas del chip de verdad.
//!
//! El chip saca una muestra cada 64 ciclos de su reloj (55930 Hz con el de
//! 3,58 MHz; 62500 Hz con el de 4 MHz); aqui se calcula a ese ritmo y se
//! promedia a la frecuencia de salida.

use crate::HZ;

const FREQ_SH: u32 = 16;
const FREQ_MASK: u32 = (1 << FREQ_SH) - 1;
const MAX_ATT: i32 = 1023;
const TL_RES_LEN: usize = 256;
const TL_TAB_LEN: usize = 13 * 2 * TL_RES_LEN;
const ENV_QUIET: u32 = (TL_TAB_LEN >> 3) as u32;
const RATE_STEPS: usize = 8;

const EG_ATT: u8 = 4;
const EG_DEC: u8 = 3;
const EG_SUS: u8 = 2;
const EG_REL: u8 = 1;
const EG_OFF: u8 = 0;

#[rustfmt::skip]
const EG_INC: [u8; 19 * RATE_STEPS] = [
    0,1, 0,1, 0,1, 0,1,
    0,1, 0,1, 1,1, 0,1,
    0,1, 1,1, 0,1, 1,1,
    0,1, 1,1, 1,1, 1,1,
    1,1, 1,1, 1,1, 1,1,
    1,1, 1,2, 1,1, 1,2,
    1,2, 1,2, 1,2, 1,2,
    1,2, 2,2, 1,2, 2,2,
    2,2, 2,2, 2,2, 2,2,
    2,2, 2,4, 2,2, 2,4,
    2,4, 2,4, 2,4, 2,4,
    2,4, 4,4, 2,4, 4,4,
    4,4, 4,4, 4,4, 4,4,
    4,4, 4,8, 4,4, 4,8,
    4,8, 4,8, 4,8, 4,8,
    4,8, 8,8, 4,8, 8,8,
    8,8, 8,8, 8,8, 8,8,
    16,16,16,16,16,16,16,16,
    0,0, 0,0, 0,0, 0,0,
];

/// Que fila de `EG_INC` toca a cada velocidad (de 0 a 127): las 32
/// primeras no se mueven, y las ultimas van a tope.
fn eg_fila(v: u32) -> usize {
    RATE_STEPS
        * match v {
            0..=31 => 18,
            32..=79 => (v as usize) & 3,
            80..=83 => 4 + (v as usize - 80),
            84..=87 => 8 + (v as usize - 84),
            88..=91 => 12 + (v as usize - 88),
            _ => 16,
        }
}

/// Cada cuantos pasos del contador se mueve (como desplazamiento).
fn eg_desplaza(v: u32) -> u32 {
    match v {
        0..=31 => 0,
        32..=79 => 11 - (v - 32) / 4,
        _ => 0,
    }
}

const DT2_TAB: [u32; 4] = [0, 384, 500, 608];

#[rustfmt::skip]
const DT1_TAB: [u8; 4 * 32] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2,
    2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 8, 8,
    1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5,
    5, 6, 6, 7, 8, 8, 9,10,11,12,13,14,16,16,16,16,
    2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7,
    8, 8, 9,10,11,12,13,14,16,17,19,20,22,22,22,22,
];

/// Los incrementos de fase de una octava, en 768 pasos (64 por semitono).
#[rustfmt::skip]
const PHASEINC_ROM: [u16; 768] = [
    1299,1300,1301,1302,1303,1304,1305,1306,1308,1309,1310,1311,1313,1314,1315,1316,
    1318,1319,1320,1321,1322,1323,1324,1325,1327,1328,1329,1330,1332,1333,1334,1335,
    1337,1338,1339,1340,1341,1342,1343,1344,1346,1347,1348,1349,1351,1352,1353,1354,
    1356,1357,1358,1359,1361,1362,1363,1364,1366,1367,1368,1369,1371,1372,1373,1374,
    1376,1377,1378,1379,1381,1382,1383,1384,1386,1387,1388,1389,1391,1392,1393,1394,
    1396,1397,1398,1399,1401,1402,1403,1404,1406,1407,1408,1409,1411,1412,1413,1414,
    1416,1417,1418,1419,1421,1422,1423,1424,1426,1427,1429,1430,1431,1432,1434,1435,
    1437,1438,1439,1440,1442,1443,1444,1445,1447,1448,1449,1450,1452,1453,1454,1455,
    1458,1459,1460,1461,1463,1464,1465,1466,1468,1469,1471,1472,1473,1474,1476,1477,
    1479,1480,1481,1482,1484,1485,1486,1487,1489,1490,1492,1493,1494,1495,1497,1498,
    1501,1502,1503,1504,1506,1507,1509,1510,1512,1513,1514,1515,1517,1518,1520,1521,
    1523,1524,1525,1526,1528,1529,1531,1532,1534,1535,1536,1537,1539,1540,1542,1543,
    1545,1546,1547,1548,1550,1551,1553,1554,1556,1557,1558,1559,1561,1562,1564,1565,
    1567,1568,1569,1570,1572,1573,1575,1576,1578,1579,1580,1581,1583,1584,1586,1587,
    1590,1591,1592,1593,1595,1596,1598,1599,1601,1602,1604,1605,1607,1608,1609,1610,
    1613,1614,1615,1616,1618,1619,1621,1622,1624,1625,1627,1628,1630,1631,1632,1633,
    1637,1638,1639,1640,1642,1643,1645,1646,1648,1649,1651,1652,1654,1655,1656,1657,
    1660,1661,1663,1664,1666,1667,1669,1670,1672,1673,1675,1676,1678,1679,1681,1682,
    1685,1686,1688,1689,1691,1692,1694,1695,1697,1698,1700,1701,1703,1704,1706,1707,
    1709,1710,1712,1713,1715,1716,1718,1719,1721,1722,1724,1725,1727,1728,1730,1731,
    1734,1735,1737,1738,1740,1741,1743,1744,1746,1748,1749,1751,1752,1754,1755,1757,
    1759,1760,1762,1763,1765,1766,1768,1769,1771,1773,1774,1776,1777,1779,1780,1782,
    1785,1786,1788,1789,1791,1793,1794,1796,1798,1799,1801,1802,1804,1806,1807,1809,
    1811,1812,1814,1815,1817,1819,1820,1822,1824,1825,1827,1828,1830,1832,1833,1835,
    1837,1838,1840,1841,1843,1845,1846,1848,1850,1851,1853,1854,1856,1858,1859,1861,
    1864,1865,1867,1868,1870,1872,1873,1875,1877,1879,1880,1882,1884,1885,1887,1888,
    1891,1892,1894,1895,1897,1899,1900,1902,1904,1906,1907,1909,1911,1912,1914,1915,
    1918,1919,1921,1923,1925,1926,1928,1930,1932,1933,1935,1937,1939,1940,1942,1944,
    1946,1947,1949,1951,1953,1954,1956,1958,1960,1961,1963,1965,1967,1968,1970,1972,
    1975,1976,1978,1980,1982,1983,1985,1987,1989,1990,1992,1994,1996,1997,1999,2001,
    2003,2004,2006,2008,2010,2011,2013,2015,2017,2019,2021,2022,2024,2026,2028,2029,
    2032,2033,2035,2037,2039,2041,2043,2044,2047,2048,2050,2052,2054,2056,2058,2059,
    2062,2063,2065,2067,2069,2071,2073,2074,2077,2078,2080,2082,2084,2086,2088,2089,
    2092,2093,2095,2097,2099,2101,2103,2104,2107,2108,2110,2112,2114,2116,2118,2119,
    2122,2123,2125,2127,2129,2131,2133,2134,2137,2139,2141,2142,2145,2146,2148,2150,
    2153,2154,2156,2158,2160,2162,2164,2165,2168,2170,2172,2173,2176,2177,2179,2181,
    2185,2186,2188,2190,2192,2194,2196,2197,2200,2202,2204,2205,2208,2209,2211,2213,
    2216,2218,2220,2222,2223,2226,2227,2230,2232,2234,2236,2238,2239,2242,2243,2246,
    2249,2251,2253,2255,2256,2259,2260,2263,2265,2267,2269,2271,2272,2275,2276,2279,
    2281,2283,2285,2287,2288,2291,2292,2295,2297,2299,2301,2303,2304,2307,2308,2311,
    2315,2317,2319,2321,2322,2325,2326,2329,2331,2333,2335,2337,2338,2341,2342,2345,
    2348,2350,2352,2354,2355,2358,2359,2362,2364,2366,2368,2370,2371,2374,2375,2378,
    2382,2384,2386,2388,2389,2392,2393,2396,2398,2400,2402,2404,2407,2410,2411,2414,
    2417,2419,2421,2423,2424,2427,2428,2431,2433,2435,2437,2439,2442,2445,2446,2449,
    2452,2454,2456,2458,2459,2462,2463,2466,2468,2470,2472,2474,2477,2480,2481,2484,
    2488,2490,2492,2494,2495,2498,2499,2502,2504,2506,2508,2510,2513,2516,2517,2520,
    2524,2526,2528,2530,2531,2534,2535,2538,2540,2542,2544,2546,2549,2552,2553,2556,
    2561,2563,2565,2567,2568,2571,2572,2575,2577,2579,2581,2583,2586,2589,2590,2593,
];

/// La forma de onda «de ruido» del LFO.
#[rustfmt::skip]
const LFO_RUIDO: [u8; 256] = [
    255,238,211,128,88,218,127,148,158,227,250,0,77,250,255,106,
    122,222,73,246,0,51,187,99,145,96,81,255,0,216,127,222,
    220,115,33,133,178,156,93,36,205,145,158,118,127,32,251,243,
    0,166,62,66,39,105,174,51,69,68,17,65,114,115,223,162,
    50,189,126,168,19,235,211,21,221,251,201,157,97,47,190,157,
    35,101,81,106,132,249,201,215,35,191,101,25,220,3,243,36,
    51,182,30,87,92,172,37,137,77,197,156,153,21,7,207,186,
    197,155,21,77,141,42,30,31,234,43,47,100,169,80,61,171,
    80,119,233,192,172,109,63,202,207,113,125,128,166,253,255,181,
    189,111,36,123,0,153,93,177,72,176,40,127,128,236,191,111,
    110,57,144,66,217,78,46,18,102,200,207,59,63,16,125,121,
    0,211,31,33,147,52,215,25,34,162,8,32,185,185,239,81,
    153,222,191,212,9,117,233,138,238,253,228,78,48,23,223,206,
    17,178,40,53,194,124,100,235,145,95,50,12,110,0,249,146,
    25,219,143,171,174,214,18,196,38,98,206,204,10,3,231,221,
    226,77,138,166,70,149,15,143,245,21,151,50,212,40,30,85,
];

#[derive(Clone, Copy, Default)]
struct Op {
    phase: u32,
    freq: u32,
    dt1: i32,
    mul: u32,
    dt1_i: u32,
    dt2: u32,
    fb_out_curr: i32,
    fb_out_prev: i32,
    mem_value: i32,
    am: bool,
    state: u8,
    eg_sh_ar: u32,
    eg_sel_ar: usize,
    tl: u32,
    volume: i32,
    eg_sh_d1r: u32,
    eg_sel_d1r: usize,
    d1l: i32,
    eg_sh_d2r: u32,
    eg_sel_d2r: usize,
    eg_sh_rr: u32,
    eg_sel_rr: usize,
    key: u32,
    ks: u32,
    ar: u32,
    d1r: u32,
    d2r: u32,
    rr: u32,
}

/// A donde va lo que saca un operador.
#[derive(Clone, Copy, PartialEq)]
enum A {
    C1 = 0,
    C2 = 1,
    M2 = 2,
    Mem = 3,
    Out = 4,
    /// El operador 1 del algoritmo 5 modula a los otros tres.
    Todos = 5,
}

/// Por algoritmo: a donde van el operador 1, el 3 y el 2, y a donde se
/// devuelve lo guardado de la muestra anterior.
const CONEXIONES: [[A; 4]; 8] = [
    [A::C1, A::Mem, A::C2, A::M2],
    [A::Mem, A::Mem, A::C2, A::M2],
    [A::C2, A::Mem, A::C2, A::M2],
    [A::C1, A::Mem, A::C2, A::C2],
    [A::C1, A::Out, A::C2, A::Mem],
    [A::Todos, A::Out, A::Out, A::M2],
    [A::C1, A::Out, A::Out, A::Mem],
    [A::Out, A::Out, A::Out, A::Mem],
];

#[derive(Clone, Copy, Default)]
struct Canal {
    /// En el orden de los registros: M1, M2, C1, C2.
    op: [Op; 4],
    kc: u32,
    kc_i: u32,
    fb_shift: u32,
    pms: u32,
    ams: u32,
    algoritmo: usize,
    izquierda: bool,
    derecha: bool,
}

pub struct Ym2151 {
    c: [Canal; 8],
    eg_cnt: u32,
    eg_timer: u32,
    lfo_phase: u32,
    lfo_timer: u32,
    lfo_overflow: u32,
    lfo_counter: u32,
    lfo_counter_add: u32,
    lfo_wsel: u8,
    amd: u32,
    pmd: i32,
    lfa: u32,
    lfp: i32,
    test: u8,
    noise: u8,
    noise_rng: u32,
    noise_p: u32,
    noise_f: u32,
    csm_req: u8,
    irq_enable: u8,
    tim_a: bool,
    tim_a_val: i32,
    timer_a_index: u32,
    tl_tab: Vec<i32>,
    sin_tab: Vec<u32>,
    freq: Vec<u32>,
    dt1_freq: [i32; 8 * 32],
    noise_tab: [u32; 32],
    // El paso a la frecuencia de salida.
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl Ym2151 {
    /// `reloj` es el del chip: 3579545 Hz en casi todas las placas, 4 MHz
    /// en las de Sega y en el X68000.
    pub fn nuevo(reloj: u32) -> Ym2151 {
        let mut tl_tab = vec![0i32; TL_TAB_LEN];
        for x in 0..TL_RES_LEN {
            let m = (65536.0 / 2f64.powf((x + 1) as f64 * (0.125 / 4.0) / 8.0)).floor();
            let mut n = (m as i32) >> 4;
            n = if n & 1 != 0 { (n >> 1) + 1 } else { n >> 1 };
            n <<= 2;
            for i in 0..13 {
                tl_tab[x * 2 + i * 2 * TL_RES_LEN] = n >> i;
                tl_tab[x * 2 + 1 + i * 2 * TL_RES_LEN] = -(n >> i);
            }
        }
        let mut sin_tab = vec![0u32; 1024];
        for (i, s) in sin_tab.iter_mut().enumerate() {
            let m = ((i * 2 + 1) as f64 * std::f64::consts::PI / 1024.0).sin();
            let o = 8.0 * (1.0 / m.abs()).ln() / 2f64.ln() / (0.125 / 4.0);
            let n = (2.0 * o) as i32;
            let n = if n & 1 != 0 { (n >> 1) + 1 } else { n >> 1 };
            *s = (n * 2 + if m >= 0.0 { 0 } else { 1 }) as u32;
        }
        // Las frecuencias: la octava de la tabla es la tercera; las de
        // abajo se sacan dividiendo y las de arriba multiplicando. Por
        // debajo y por encima se repite el extremo.
        let mut freq = vec![0u32; 11 * 768];
        for i in 0..768 {
            let base = (PHASEINC_ROM[i] as u32 * 64) & 0xFFFF_FFC0;
            freq[768 + 2 * 768 + i] = base;
            for j in 0..2 {
                freq[768 + j * 768 + i] = (base >> (2 - j)) & 0xFFFF_FFC0;
            }
            for j in 3..8 {
                freq[768 + j * 768 + i] = base << (j - 2);
            }
        }
        for i in 0..768 {
            freq[i] = freq[768];
        }
        for j in 8..10 {
            for i in 0..768 {
                freq[768 + j * 768 + i] = freq[768 + 8 * 768 - 1];
            }
        }
        let mut dt1_freq = [0i32; 8 * 32];
        for j in 0..4 {
            for i in 0..32 {
                let v = DT1_TAB[j * 32 + i] as i32 * 64;
                dt1_freq[j * 32 + i] = v;
                dt1_freq[(j + 4) * 32 + i] = -v;
            }
        }
        let mut noise_tab = [0u32; 32];
        for (i, n) in noise_tab.iter_mut().enumerate() {
            let j = 32 - if i != 31 { i } else { 30 };
            *n = (65536.0 / (j as f64 * 32.0)) as u32 * 64;
        }
        let mut y = Ym2151 {
            c: [Canal::default(); 8],
            eg_cnt: 0,
            eg_timer: 0,
            lfo_phase: 0,
            lfo_timer: 0,
            lfo_overflow: 0,
            lfo_counter: 0,
            lfo_counter_add: 0,
            lfo_wsel: 0,
            amd: 0,
            pmd: 0,
            lfa: 0,
            lfp: 0,
            test: 0,
            noise: 0,
            noise_rng: 0,
            noise_p: 0,
            noise_f: noise_tab[0],
            csm_req: 0,
            irq_enable: 0,
            tim_a: false,
            tim_a_val: 0,
            timer_a_index: 0,
            tl_tab,
            sin_tab,
            freq,
            dt1_freq,
            noise_tab,
            por_muestra: (reloj as f64 / 64.0) / HZ as f64,
            fase: 0.0,
            ultima: (0.0, 0.0),
        };
        for c in y.c.iter_mut() {
            c.kc_i = 768;
            for o in c.op.iter_mut() {
                o.volume = MAX_ATT;
            }
        }
        // El arranque del chip: todos los registros a cero.
        y.escribir(0x1B, 0);
        y.escribir(0x18, 0);
        for r in 0x20..=0xFFu8 {
            y.escribir(r, 0);
        }
        y
    }

    fn frecuencia_de(&self, kc_i: u32, o: &Op) -> u32 {
        (self.freq[(kc_i + o.dt2) as usize].wrapping_add(o.dt1 as u32).wrapping_mul(o.mul)) >> 1
    }

    /// Las velocidades de la envolvente de un operador, segun la nota.
    fn refrescar_eg(o: &mut Op, kc: u32) {
        let v = kc >> o.ks;
        if o.ar + v < 32 + 62 {
            o.eg_sh_ar = eg_desplaza(o.ar + v);
            o.eg_sel_ar = eg_fila(o.ar + v);
        } else {
            o.eg_sh_ar = 0;
            o.eg_sel_ar = 17 * RATE_STEPS;
        }
        o.eg_sh_d1r = eg_desplaza(o.d1r + v);
        o.eg_sel_d1r = eg_fila(o.d1r + v);
        o.eg_sh_d2r = eg_desplaza(o.d2r + v);
        o.eg_sel_d2r = eg_fila(o.d2r + v);
        o.eg_sh_rr = eg_desplaza(o.rr + v);
        o.eg_sel_rr = eg_fila(o.rr + v);
    }

    fn tecla(o: &mut Op, pulsar: bool, cual: u32, eg_cnt: u32) {
        if pulsar {
            if o.key == 0 {
                o.phase = 0;
                o.state = EG_ATT;
                o.volume += (!o.volume * EG_INC[o.eg_sel_ar + ((eg_cnt >> o.eg_sh_ar) & 7) as usize] as i32) >> 4;
                if o.volume <= 0 {
                    o.volume = 0;
                    o.state = EG_DEC;
                }
            }
            o.key |= cual;
        } else if o.key != 0 {
            o.key &= !cual;
            if o.key == 0 && o.state > EG_REL {
                o.state = EG_REL;
            }
        }
    }

    pub fn escribir(&mut self, r: u8, v: u8) {
        let canal = (r & 7) as usize;
        let n_op = ((r & 0x18) >> 3) as usize;
        match r & 0xE0 {
            0x00 => match r {
                0x01 => {
                    self.test = v;
                    if v & 2 != 0 {
                        self.lfo_phase = 0;
                    }
                }
                0x08 => {
                    let eg_cnt = self.eg_cnt;
                    let c = &mut self.c[(v & 7) as usize];
                    for (i, bit) in [0x08u8, 0x20, 0x10, 0x40].into_iter().enumerate() {
                        Self::tecla(&mut c.op[i], v & bit != 0, 1, eg_cnt);
                    }
                }
                0x0F => {
                    self.noise = v;
                    self.noise_f = self.noise_tab[(v & 0x1F) as usize];
                }
                0x10 => self.timer_a_index = (self.timer_a_index & 0x003) | ((v as u32) << 2),
                0x11 => self.timer_a_index = (self.timer_a_index & 0x3FC) | (v as u32 & 3),
                0x14 => {
                    self.irq_enable = v;
                    if v & 0x01 != 0 {
                        if !self.tim_a {
                            self.tim_a = true;
                            self.tim_a_val = 1024 - self.timer_a_index as i32;
                        }
                    } else {
                        self.tim_a = false;
                    }
                }
                0x18 => {
                    self.lfo_overflow = (1u32 << ((15 - (v >> 4)) + 3)) << 10;
                    self.lfo_counter_add = 0x10 + (v as u32 & 0x0F);
                }
                0x19 => {
                    if v & 0x80 != 0 {
                        self.pmd = (v & 0x7F) as i32;
                    } else {
                        self.amd = (v & 0x7F) as u32;
                    }
                }
                0x1B => self.lfo_wsel = v & 3,
                _ => {}
            },
            0x20 => match r & 0x18 {
                0x00 => {
                    let c = &mut self.c[canal];
                    c.fb_shift = match (v >> 3) & 7 {
                        0 => 0,
                        n => n as u32 + 6,
                    };
                    c.izquierda = v & 0x40 != 0;
                    c.derecha = v & 0x80 != 0;
                    c.algoritmo = (v & 7) as usize;
                }
                0x08 => {
                    let v = (v & 0x7F) as u32;
                    if v != self.c[canal].kc {
                        let kc_i = ((v - (v >> 2)) * 64 + 768) | (self.c[canal].kc_i & 63);
                        self.c[canal].kc = v;
                        self.c[canal].kc_i = kc_i;
                        for i in 0..4 {
                            let mut o = self.c[canal].op[i];
                            o.dt1 = self.dt1_freq[(o.dt1_i + (v >> 2)) as usize];
                            o.freq = self.frecuencia_de(kc_i, &o);
                            Self::refrescar_eg(&mut o, v);
                            self.c[canal].op[i] = o;
                        }
                    }
                }
                0x10 => {
                    let v = (v >> 2) as u32;
                    if v != self.c[canal].kc_i & 63 {
                        let kc_i = v | (self.c[canal].kc_i & !63);
                        self.c[canal].kc_i = kc_i;
                        for i in 0..4 {
                            let o = self.c[canal].op[i];
                            self.c[canal].op[i].freq = self.frecuencia_de(kc_i, &o);
                        }
                    }
                }
                _ => {
                    self.c[canal].pms = ((v >> 4) & 7) as u32;
                    self.c[canal].ams = (v & 3) as u32;
                }
            },
            _ => {
                let (kc, kc_i) = (self.c[canal].kc, self.c[canal].kc_i);
                let mut o = self.c[canal].op[n_op];
                match r & 0xE0 {
                    0x40 => {
                        o.dt1_i = ((v & 0x70) as u32) << 1;
                        o.mul = match v & 0x0F {
                            0 => 1,
                            m => (m as u32) << 1,
                        };
                        o.dt1 = self.dt1_freq[(o.dt1_i + (kc >> 2)) as usize];
                        o.freq = self.frecuencia_de(kc_i, &o);
                    }
                    0x60 => o.tl = ((v & 0x7F) as u32) << 3,
                    0x80 => {
                        o.ks = 5 - (v >> 6) as u32;
                        o.ar = match v & 0x1F {
                            0 => 0,
                            a => 32 + ((a as u32) << 1),
                        };
                        Self::refrescar_eg(&mut o, kc);
                    }
                    0xA0 => {
                        o.am = v & 0x80 != 0;
                        o.d1r = match v & 0x1F {
                            0 => 0,
                            a => 32 + ((a as u32) << 1),
                        };
                        Self::refrescar_eg(&mut o, kc);
                    }
                    0xC0 => {
                        o.dt2 = DT2_TAB[(v >> 6) as usize];
                        o.freq = self.frecuencia_de(kc_i, &o);
                        o.d2r = match v & 0x1F {
                            0 => 0,
                            a => 32 + ((a as u32) << 1),
                        };
                        Self::refrescar_eg(&mut o, kc);
                    }
                    _ => {
                        let d1l = (v >> 4) as i32;
                        o.d1l = (if d1l != 15 { d1l } else { d1l + 16 }) * 32;
                        o.rr = 34 + (((v & 0x0F) as u32) << 2);
                        Self::refrescar_eg(&mut o, kc);
                    }
                }
                self.c[canal].op[n_op] = o;
            }
        }
    }

    #[inline]
    fn op_calc(&self, phase: u32, env: u32, pm: i32) -> i32 {
        let i = ((phase & !FREQ_MASK) as i32).wrapping_add(pm.wrapping_shl(15));
        let p = (env << 3) + self.sin_tab[((i >> FREQ_SH) & 1023) as usize];
        self.tl_tab.get(p as usize).copied().unwrap_or(0)
    }

    #[inline]
    fn op_calc1(&self, phase: u32, env: u32, pm: i32) -> i32 {
        let i = ((phase & !FREQ_MASK) as i32).wrapping_add(pm);
        let p = (env << 3) + self.sin_tab[((i >> FREQ_SH) & 1023) as usize];
        self.tl_tab.get(p as usize).copied().unwrap_or(0)
    }

    /// Lo que saca un canal en esta muestra.
    fn canal(&mut self, n: usize) -> i32 {
        let c = self.c[n];
        let con = CONEXIONES[c.algoritmo];
        // c1, c2, m2, mem y la salida.
        let mut v = [0i32; 5];
        v[con[3] as usize] = c.op[0].mem_value;
        let am = if c.ams != 0 { self.lfa << (c.ams - 1) } else { 0 };
        let env_de = |o: &Op| o.tl.wrapping_add(o.volume as u32).wrapping_add(if o.am { am } else { 0 });
        // El operador 1, con su realimentacion.
        let mut o1 = c.op[0];
        let env = env_de(&o1);
        let mut out = o1.fb_out_prev + o1.fb_out_curr;
        o1.fb_out_prev = o1.fb_out_curr;
        if con[0] == A::Todos {
            v[A::Mem as usize] = o1.fb_out_prev;
            v[A::C1 as usize] = o1.fb_out_prev;
            v[A::C2 as usize] = o1.fb_out_prev;
        } else {
            v[con[0] as usize] = o1.fb_out_prev;
        }
        o1.fb_out_curr = 0;
        if env < ENV_QUIET {
            if c.fb_shift == 0 {
                out = 0;
            }
            o1.fb_out_curr = self.op_calc1(o1.phase, env, out.wrapping_shl(c.fb_shift));
        }
        // El 2 (modulado por m2), el 3 (por c1) y el 4 (por c2).
        let env = env_de(&c.op[1]);
        if env < ENV_QUIET {
            v[con[2] as usize] += self.op_calc(c.op[1].phase, env, v[A::M2 as usize]);
        }
        let env = env_de(&c.op[2]);
        if env < ENV_QUIET {
            v[con[1] as usize] += self.op_calc(c.op[2].phase, env, v[A::C1 as usize]);
        }
        let env = env_de(&c.op[3]);
        if n == 7 && self.noise & 0x80 != 0 {
            // El ruido sustituye al ultimo operador del canal 8.
            let nivel = if env < 0x3FF { ((env ^ 0x3FF) * 2) as i32 } else { 0 };
            v[A::Out as usize] += if self.noise_rng & 0x10000 != 0 { nivel } else { -nivel };
        } else if env < ENV_QUIET {
            v[A::Out as usize] += self.op_calc(c.op[3].phase, env, v[A::C2 as usize]);
        }
        o1.mem_value = v[A::Mem as usize];
        self.c[n].op[0] = o1;
        v[A::Out as usize]
    }

    fn avanzar_eg(&mut self) {
        self.eg_timer += 1;
        // La envolvente da un paso cada tres muestras.
        while self.eg_timer >= 3 {
            self.eg_timer -= 3;
            self.eg_cnt = self.eg_cnt.wrapping_add(1);
            let cnt = self.eg_cnt;
            for c in self.c.iter_mut() {
                for o in c.op.iter_mut() {
                    match o.state {
                        EG_ATT => {
                            if cnt & ((1 << o.eg_sh_ar) - 1) == 0 {
                                o.volume += (!o.volume * EG_INC[o.eg_sel_ar + ((cnt >> o.eg_sh_ar) & 7) as usize] as i32) >> 4;
                                if o.volume <= 0 {
                                    o.volume = 0;
                                    o.state = EG_DEC;
                                }
                            }
                        }
                        EG_DEC => {
                            if cnt & ((1 << o.eg_sh_d1r) - 1) == 0 {
                                o.volume += EG_INC[o.eg_sel_d1r + ((cnt >> o.eg_sh_d1r) & 7) as usize] as i32;
                                if o.volume >= o.d1l {
                                    o.state = EG_SUS;
                                }
                            }
                        }
                        EG_SUS => {
                            if cnt & ((1 << o.eg_sh_d2r) - 1) == 0 {
                                o.volume += EG_INC[o.eg_sel_d2r + ((cnt >> o.eg_sh_d2r) & 7) as usize] as i32;
                                if o.volume >= MAX_ATT {
                                    o.volume = MAX_ATT;
                                    o.state = EG_OFF;
                                }
                            }
                        }
                        EG_REL => {
                            if cnt & ((1 << o.eg_sh_rr) - 1) == 0 {
                                o.volume += EG_INC[o.eg_sel_rr + ((cnt >> o.eg_sh_rr) & 7) as usize] as i32;
                                if o.volume >= MAX_ATT {
                                    o.volume = MAX_ATT;
                                    o.state = EG_OFF;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// El LFO, el ruido y las fases de los operadores.
    fn avanzar(&mut self) {
        if self.test & 2 != 0 {
            self.lfo_phase = 0;
        } else {
            self.lfo_timer += 1 << 10;
            if self.lfo_timer >= self.lfo_overflow {
                self.lfo_timer -= self.lfo_overflow;
                self.lfo_counter += self.lfo_counter_add;
                self.lfo_phase = (self.lfo_phase + (self.lfo_counter >> 4)) & 255;
                self.lfo_counter &= 15;
            }
        }
        let i = self.lfo_phase as i32;
        // `a` es el tremolo (de 0 a 255) y `p` el vibrato (de -128 a 127).
        let (a, p) = match self.lfo_wsel {
            // Diente de sierra.
            0 => (255 - i, if i < 128 { i } else { i - 255 }),
            // Cuadrada.
            1 => {
                if i < 128 {
                    (255, 128)
                } else {
                    (0, -128)
                }
            }
            // Triangular.
            2 => (
                if i < 128 { 255 - i * 2 } else { i * 2 - 256 },
                if i < 64 {
                    i * 2
                } else if i < 128 {
                    255 - i * 2
                } else if i < 192 {
                    256 - i * 2
                } else {
                    i * 2 - 511
                },
            ),
            _ => {
                let a = LFO_RUIDO[i as usize] as i32;
                (a, a - 128)
            }
        };
        self.lfa = (a * self.amd as i32 / 128) as u32;
        self.lfp = p * self.pmd / 128;
        self.noise_p += self.noise_f;
        let pasos = self.noise_p >> 16;
        self.noise_p &= 0xFFFF;
        for _ in 0..pasos {
            let j = ((self.noise_rng ^ (self.noise_rng >> 3)) & 1) ^ 1;
            self.noise_rng = (j << 16) | (self.noise_rng >> 1);
        }
        for n in 0..8 {
            let c = self.c[n];
            let mut vibrato = 0i32;
            if c.pms != 0 {
                vibrato = if c.pms < 6 { self.lfp >> (6 - c.pms) } else { self.lfp << (c.pms - 5) };
            }
            for i in 0..4 {
                let o = c.op[i];
                let mas = if vibrato != 0 { self.frecuencia_de((c.kc_i as i32 + vibrato) as u32, &o) } else { o.freq };
                self.c[n].op[i].phase = o.phase.wrapping_add(mas);
            }
        }
        // El modo CSM: el temporizador A pulsa todas las teclas un momento.
        if self.csm_req != 0 {
            let (pulsar, queda) = if self.csm_req == 2 { (true, 1) } else { (false, 0) };
            let cnt = self.eg_cnt;
            for c in self.c.iter_mut() {
                for o in c.op.iter_mut() {
                    Self::tecla(o, pulsar, 2, cnt);
                }
            }
            self.csm_req = queda;
        }
    }

    /// Una muestra al ritmo del chip, sin escalar.
    fn muestra_propia(&mut self) -> (i32, i32) {
        self.avanzar_eg();
        let (mut izq, mut der) = (0i32, 0i32);
        for n in 0..8 {
            let v = self.canal(n);
            if self.c[n].izquierda {
                izq += v;
            }
            if self.c[n].derecha {
                der += v;
            }
        }
        self.avanzar();
        if self.tim_a {
            self.tim_a_val -= 1;
            if self.tim_a_val <= 0 {
                self.tim_a_val += 1024 - self.timer_a_index as i32;
                if self.irq_enable & 0x80 != 0 {
                    self.csm_req = 2;
                }
            }
        }
        (izq, der)
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 por lado
    /// (la escala es la del chip sobre 16 bits, como en libvgm).
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        let (mut izq, mut der, mut n) = (0i64, 0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            let (l, r) = self.muestra_propia();
            izq += l as i64;
            der += r as i64;
            n += 1;
        }
        if n > 0 {
            let escala = n as f64 * 32768.0;
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const RELOJ: u32 = 3_579_545;

    /// Un seno puro en el canal 1: algoritmo 7 con solo el ultimo operador
    /// sonando, en el LA de la octava 4 (codigo de nota 0x4A: 440 Hz con el
    /// reloj de 3,58 MHz).
    fn seno_puro(y: &mut Ym2151) {
        y.escribir(0x20, 0xC7); // los dos lados, sin realimentacion, algoritmo 7
        y.escribir(0x28, 0x4A);
        y.escribir(0x30, 0x00);
        for (i, tl) in [(0u8, 0x7F), (0x08, 0x7F), (0x10, 0x7F), (0x18, 0x00)] {
            y.escribir(0x40 + i, 0x01); // multiplo 1
            y.escribir(0x60 + i, tl);
            y.escribir(0x80 + i, 0x1F); // ataque al maximo
            y.escribir(0xA0 + i, 0x00);
            y.escribir(0xC0 + i, 0x00);
            y.escribir(0xE0 + i, 0x0F); // suelta al maximo
        }
        y.escribir(0x08, 0x78); // tecla: los cuatro operadores del canal 1
    }

    fn tocar(y: &mut Ym2151, pares: usize) -> Vec<i16> {
        let mut s = Vec::with_capacity(pares * 2);
        for _ in 0..pares {
            let (l, r) = y.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    #[test]
    fn un_operador_solo_es_un_seno_en_su_nota() {
        let mut y = Ym2151::nuevo(RELOJ);
        seno_puro(&mut y);
        let s = tocar(&mut y, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0).abs() < 1.5, "{hz} Hz");
        // A tope, un canal llega a un cuarto de la escala (8188 de 32768).
        let pico = s[4000..].iter().map(|v| v.abs()).max().unwrap();
        assert!((7900..=8300).contains(&pico), "pico {pico}");
        // Una octava arriba, el doble; y con otro reloj, la nota se mueve
        // con el.
        y.escribir(0x28, 0x5A);
        let s = tocar(&mut y, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 880.0).abs() < 3.0, "{hz} Hz");
        let mut y = Ym2151::nuevo(4_000_000);
        seno_puro(&mut y);
        let s = tocar(&mut y, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0 * 4_000_000.0 / 3_579_545.0).abs() < 2.0, "{hz} Hz");
    }

    #[test]
    fn la_tecla_el_reparto_y_la_envolvente() {
        let mut y = Ym2151::nuevo(RELOJ);
        // Sin pulsar nada no suena.
        assert!(tocar(&mut y, 2000).iter().all(|v| *v == 0));
        seno_puro(&mut y);
        y.escribir(0x20, 0x47); // solo a la izquierda
        let s = tocar(&mut y, 8000);
        assert!(s.chunks_exact(2).all(|p| p[1] == 0) && s.iter().step_by(2).any(|v| v.abs() > 7000));
        // Al soltar, con la suelta al maximo, se calla enseguida.
        y.escribir(0x08, 0x00);
        let s = tocar(&mut y, 8000);
        assert!(s[8000..].iter().all(|v| *v == 0));
        // Con la suelta lenta, tarda: a los 50 ms aun se oye, mas flojo.
        seno_puro(&mut y);
        y.escribir(0xF8, 0x06);
        tocar(&mut y, 4000);
        y.escribir(0x08, 0x00);
        let s = tocar(&mut y, 4410);
        let cola = s[4000..].iter().map(|v| v.abs()).max().unwrap();
        assert!(cola > 20 && cola < 7000, "cola {cola}");
    }

    #[test]
    fn la_modulacion_el_vibrato_y_el_ruido_cambian_el_sonido() {
        // Con el operador 3 modulando al 4 (algoritmo 4... el 6 los suma),
        // la onda deja de ser un seno: aparecen armonicos.
        let armonicos = |s: &[i16]| {
            // Cuantas veces cambia de sentido la onda por segundo.
            let izq: Vec<i32> = s.iter().step_by(2).map(|v| *v as i32).collect();
            izq.windows(3).filter(|w| (w[1] - w[0]).signum() * (w[2] - w[1]).signum() < 0).count()
        };
        let mut y = Ym2151::nuevo(RELOJ);
        seno_puro(&mut y);
        let limpio = armonicos(&tocar(&mut y, 22050));
        let mut y = Ym2151::nuevo(RELOJ);
        seno_puro(&mut y);
        y.escribir(0x20, 0xC4); // algoritmo 4: el operador 3 (C1)... M2 modula a C2
        y.escribir(0x68, 0x10); // M2 a buen volumen
        y.escribir(0x48, 0x03); // y al triple de frecuencia
        let modulado = armonicos(&tocar(&mut y, 22050));
        assert!(modulado > limpio * 2, "{modulado} y {limpio}");
        // El vibrato: la nota sube y baja.
        let mut y = Ym2151::nuevo(RELOJ);
        seno_puro(&mut y);
        y.escribir(0x18, 0xC8); // LFO rapido
        y.escribir(0x1B, 0x02); // triangular
        y.escribir(0x19, 0xFF); // profundidad del vibrato al maximo
        y.escribir(0x38, 0x70); // sensibilidad del canal al maximo
        let s = tocar(&mut y, 44100);
        let periodos: Vec<usize> = {
            let izq: Vec<i16> = s.iter().step_by(2).copied().collect();
            let cruces: Vec<usize> = (1..izq.len()).filter(|i| izq[i - 1] < 0 && izq[*i] >= 0).collect();
            cruces.windows(2).map(|w| w[1] - w[0]).collect()
        };
        let (min, max) = (periodos.iter().min().unwrap(), periodos.iter().max().unwrap());
        assert!(max > &(min * 2), "periodos de {min} a {max}");
        // El ruido en el canal 8.
        let mut y = Ym2151::nuevo(RELOJ);
        for r in [0x27u8, 0x2F] {
            y.escribir(r, if r == 0x27 { 0xC7 } else { 0x4A });
        }
        for i in [0x07u8, 0x0F, 0x17, 0x1F] {
            y.escribir(0x60 + i, if i == 0x1F { 0 } else { 0x7F });
            y.escribir(0x80 + i, 0x1F);
            y.escribir(0xE0 + i, 0x0F);
        }
        y.escribir(0x0F, 0x9F);
        y.escribir(0x08, 0x7F);
        let s = tocar(&mut y, 22050);
        let ruido = armonicos(&s);
        assert!(ruido > limpio * 4 && s.iter().any(|v| v.abs() > 1500), "{ruido} y {limpio}");
    }
}
