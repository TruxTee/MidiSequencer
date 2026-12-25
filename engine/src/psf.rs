//! Reads a PSF2 console font with its unicode table: the screen emulator draws the Pi's own
//! glyphs from it, and a test checks that the font holds every character the screen uses.

pub struct Font<'a> {
    pub width: usize,
    pub height: usize,
    row_bytes: usize,
    glyphs: &'a [u8],
    /// Character to glyph index, sorted by character.
    map: Vec<(char, usize)>,
}

impl<'a> Font<'a> {
    pub fn parse(d: &'a [u8]) -> Option<Font<'a>> {
        let word = |i: usize| d.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        if word(0)? != 0x864A_B572 || word(3)? & 1 == 0 {
            return None;
        }
        let (start, count, size, height, width) = (word(2)?, word(4)?, word(5)?, word(6)?, word(7)?);
        let glyphs = d.get(start..start + count * size)?;
        let mut map = Vec::new();
        // One entry per glyph, ended by 0xFF; sequences after 0xFE are skipped.
        for (i, entry) in d.get(start + count * size..)?.split(|b| *b == 0xFF).take(count).enumerate() {
            let single = entry.split(|b| *b == 0xFE).next().unwrap_or(&[]);
            if let Ok(s) = std::str::from_utf8(single) {
                map.extend(s.chars().map(|c| (c, i)));
            }
        }
        map.sort_unstable();
        Some(Font { width, height, row_bytes: width.div_ceil(8), glyphs, map })
    }

    pub fn has(&self, c: char) -> bool {
        self.index(c).is_some()
    }

    fn index(&self, c: char) -> Option<usize> {
        self.map.binary_search_by_key(&c, |x| x.0).ok().map(|i| self.map[i].1)
    }

    /// Whether pixel (x, y) of `c`'s glyph is lit; a missing character draws as `?`.
    pub fn lit(&self, c: char, x: usize, y: usize) -> bool {
        let Some(g) = self.index(c).or_else(|| self.index('?')) else { return false };
        let b = self.glyphs.get(g * self.row_bytes * self.height + y * self.row_bytes + x / 8).copied().unwrap_or(0);
        b & (0x80 >> (x % 8)) != 0
    }
}
