//! `lua_zio.rs` -- port of `java/src/kurumi/LuaZIO.java`
//!
//! Buffered input used by the loader/parser.  The Java implementation streams
//! through a reader callback; this port loads the chunk into memory first
//! (which also makes binary chunks and `loadstring` simpler).

pub struct ZIO {
    pub data: Vec<u8>,
    pub pos: usize,
}

impl ZIO {
    pub fn from_bytes(data: Vec<u8>) -> ZIO {
        ZIO { data, pos: 0 }
    }

    pub fn new() -> ZIO {
        ZIO {
            data: Vec::new(),
            pos: 0,
        }
    }

    pub fn getc(&mut self) -> Option<u8> {
        if self.pos < self.data.len() {
            let c = self.data[self.pos];
            self.pos += 1;
            Some(c)
        } else {
            None
        }
    }

    pub fn ungetc(&mut self) {
        if self.pos > 0 {
            self.pos -= 1;
        }
    }

    pub fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    pub fn lookahead(&self) -> Option<u8> {
        self.peek()
    }

    pub fn eof(&self) -> bool {
        self.pos >= self.data.len()
    }
}

impl Default for ZIO {
    fn default() -> Self {
        ZIO::new()
    }
}

/// Port of `luaZ_initbuffer` (the buffer is a `Vec` in this port).
pub fn lua_z_initbuffer() {}

/// Port of `luaZ_openspace`.
pub fn lua_z_openspace(n: usize) -> Vec<u8> {
    vec![0u8; n]
}
