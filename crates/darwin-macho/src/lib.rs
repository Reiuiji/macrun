//! Pure-Rust 64-bit Mach-O and Fat/Universal binary parser.

pub mod chained_fixups;
pub mod constants;
pub mod dyld_info;
pub mod fat;
pub mod leb128;

use std::fmt;

pub use chained_fixups::{ChainedFixups, ChainedImport, ChainedSegmentStarts};
pub use constants::*;
pub use dyld_info::{BindEntry, ExportedSymbol, RebaseEntry};
pub use fat::{BinaryContainer, FatArch};

#[derive(Debug, Clone)]
pub enum MachOError {
    UnexpectedEof(&'static str),
    InvalidMagic(u32),
    ArchNotFound(u32),
    Unsupported(&'static str),
    Malformed(&'static str),
}

impl fmt::Display for MachOError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MachOError::UnexpectedEof(ctx) => write!(f, "unexpected EOF while reading {ctx}"),
            MachOError::InvalidMagic(m) => write!(f, "invalid Mach-O magic: 0x{m:08x}"),
            MachOError::ArchNotFound(cpu) => {
                write!(f, "architecture {} (0x{cpu:08x}) not found in Fat binary", cpu_type_name(*cpu))
            }
            MachOError::Unsupported(msg) => write!(f, "unsupported Mach-O feature: {msg}"),
            MachOError::Malformed(msg) => write!(f, "malformed Mach-O: {msg}"),
        }
    }
}

impl std::error::Error for MachOError {}

#[derive(Debug, Clone)]
pub struct MachHeader64 {
    pub magic: u32,
    pub cpu_type: u32,
    pub cpu_subtype: u32,
    pub filetype: u32,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
    pub reserved: u32,
}

#[derive(Debug, Clone)]
pub struct Section64 {
    pub sectname: String,
    pub segname: String,
    pub addr: u64,
    pub size: u64,
    pub offset: u32,
    pub align: u32,
    pub reloff: u32,
    pub nreloc: u32,
    pub flags: u32,
    pub reserved1: u32,
    pub reserved2: u32,
    pub reserved3: u32,
}

impl Section64 {
    pub fn section_type(&self) -> u32 {
        self.flags & SECTION_TYPE_MASK
    }
}

#[derive(Debug, Clone)]
pub struct Segment64 {
    pub segname: String,
    pub vmaddr: u64,
    pub vmsize: u64,
    pub fileoff: u64,
    pub filesize: u64,
    pub maxprot: u32,
    pub initprot: u32,
    pub nsects: u32,
    pub flags: u32,
    pub sections: Vec<Section64>,
}

#[derive(Debug, Clone)]
pub struct DylibCommand {
    pub name: String,
    pub cmd: u32,
    pub timestamp: u32,
    pub current_version: u32,
    pub compatibility_version: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryPoint {
    /// LC_MAIN: file offset relative to __TEXT vmaddr
    Main { entryoff: u64, stacksize: u64 },
    /// LC_UNIXTHREAD: raw virtual address
    UnixThread { pc: u64 },
}

#[derive(Debug, Clone)]
pub struct Nlist64 {
    pub name: String,
    pub n_type: u8,
    pub n_sect: u8,
    pub n_desc: u16,
    pub n_value: u64,
}

#[derive(Debug, Clone, Default)]
pub struct DyldInfoData {
    pub rebase_off: u32,
    pub rebase_size: u32,
    pub bind_off: u32,
    pub bind_size: u32,
    pub weak_bind_off: u32,
    pub weak_bind_size: u32,
    pub lazy_bind_off: u32,
    pub lazy_bind_size: u32,
    pub export_off: u32,
    pub export_size: u32,
}

#[derive(Debug, Clone)]
pub struct BuildVersion {
    pub platform: u32,
    pub minos: u32,
    pub sdk: u32,
}

#[derive(Debug, Clone)]
pub struct MachO<'a> {
    pub raw: &'a [u8],
    pub header: MachHeader64,
    pub segments: Vec<Segment64>,
    pub dylibs: Vec<DylibCommand>,
    pub id_dylib: Option<String>,
    pub dylinker: Option<String>,
    pub rpaths: Vec<String>,
    pub entry_point: Option<EntryPoint>,
    pub uuid: Option<[u8; 16]>,
    pub build_version: Option<BuildVersion>,
    pub symbols: Vec<Nlist64>,
    pub indirect_symbols: Vec<u32>,
    pub dyld_info: Option<DyldInfoData>,
    pub rebases: Vec<RebaseEntry>,
    pub binds: Vec<BindEntry>,
    pub weak_binds: Vec<BindEntry>,
    pub lazy_binds: Vec<BindEntry>,
    pub exports: Vec<ExportedSymbol>,
    pub chained_fixups: Option<ChainedFixups>,
}

fn read_u16(data: &[u8], off: usize) -> Result<u16, MachOError> {
    if off + 2 > data.len() {
        return Err(MachOError::UnexpectedEof("u16"));
    }
    Ok(u16::from_le_bytes(data[off..off + 2].try_into().unwrap()))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32, MachOError> {
    if off + 4 > data.len() {
        return Err(MachOError::UnexpectedEof("u32"));
    }
    Ok(u32::from_le_bytes(data[off..off + 4].try_into().unwrap()))
}

fn read_u64(data: &[u8], off: usize) -> Result<u64, MachOError> {
    if off + 8 > data.len() {
        return Err(MachOError::UnexpectedEof("u64"));
    }
    Ok(u64::from_le_bytes(data[off..off + 8].try_into().unwrap()))
}

fn read_fixed_str(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn read_lc_str(cmd_bytes: &[u8], str_off: usize) -> Result<String, MachOError> {
    if str_off >= cmd_bytes.len() {
        return Err(MachOError::Malformed("lc_str offset out of bounds"));
    }
    let slice = &cmd_bytes[str_off..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    Ok(String::from_utf8_lossy(&slice[..end]).into_owned())
}

impl<'a> MachO<'a> {
    /// Parse a thin or Fat binary, selecting `preferred_cpu` if Fat.
    pub fn parse_for_cpu(data: &'a [u8], preferred_cpu: u32) -> Result<Self, MachOError> {
        let container = BinaryContainer::parse(data)?;
        let slice = container.slice_for_cpu(preferred_cpu)?;
        Self::parse(slice)
    }

    /// Parse a single thin 64-bit Mach-O image.
    pub fn parse(data: &'a [u8]) -> Result<Self, MachOError> {
        if data.len() < 32 {
            return Err(MachOError::UnexpectedEof("mach_header_64"));
        }
        let magic = read_u32(data, 0)?;
        if magic != MH_MAGIC_64 {
            return Err(MachOError::InvalidMagic(magic));
        }

        let header = MachHeader64 {
            magic,
            cpu_type: read_u32(data, 4)?,
            cpu_subtype: read_u32(data, 8)?,
            filetype: read_u32(data, 12)?,
            ncmds: read_u32(data, 16)?,
            sizeofcmds: read_u32(data, 20)?,
            flags: read_u32(data, 24)?,
            reserved: read_u32(data, 28)?,
        };

        let mut segments = Vec::new();
        let mut dylibs = Vec::new();
        let mut id_dylib = None;
        let mut dylinker = None;
        let mut rpaths = Vec::new();
        let mut entry_point = None;
        let mut uuid = None;
        let mut build_version = None;
        let mut symtab_info: Option<(u32, u32, u32, u32)> = None;
        let mut indirect_info: Option<(u32, u32)> = None;
        let mut dyld_info: Option<DyldInfoData> = None;
        let mut exports_trie_linkedit: Option<(u32, u32)> = None;
        let mut chained_fixups_linkedit: Option<(u32, u32)> = None;

        let mut offset = 32usize;
        let cmds_end = 32usize
            .checked_add(header.sizeofcmds as usize)
            .ok_or(MachOError::Malformed("sizeofcmds overflow"))?;
        if cmds_end > data.len() {
            return Err(MachOError::UnexpectedEof("load commands"));
        }

        for _ in 0..header.ncmds {
            if offset + 8 > cmds_end {
                return Err(MachOError::UnexpectedEof("load_command header"));
            }
            let cmd = read_u32(data, offset)?;
            let cmdsize = read_u32(data, offset + 4)? as usize;
            if cmdsize < 8 || offset + cmdsize > cmds_end {
                return Err(MachOError::Malformed("invalid load command size"));
            }
            let cmd_bytes = &data[offset..offset + cmdsize];

            match cmd {
                LC_SEGMENT_64 => {
                    if cmdsize < 72 {
                        return Err(MachOError::Malformed("LC_SEGMENT_64 too small"));
                    }
                    let segname = read_fixed_str(&cmd_bytes[8..24]);
                    let vmaddr = read_u64(cmd_bytes, 24)?;
                    let vmsize = read_u64(cmd_bytes, 32)?;
                    let fileoff = read_u64(cmd_bytes, 40)?;
                    let filesize = read_u64(cmd_bytes, 48)?;
                    let maxprot = read_u32(cmd_bytes, 56)?;
                    let initprot = read_u32(cmd_bytes, 60)?;
                    let nsects = read_u32(cmd_bytes, 64)?;
                    let flags = read_u32(cmd_bytes, 68)?;

                    let mut sections = Vec::with_capacity(nsects as usize);
                    let mut s_off = 72usize;
                    for _ in 0..nsects {
                        if s_off + 80 > cmdsize {
                            return Err(MachOError::Malformed("section_64 out of segment command"));
                        }
                        let sb = &cmd_bytes[s_off..s_off + 80];
                        sections.push(Section64 {
                            sectname: read_fixed_str(&sb[0..16]),
                            segname: read_fixed_str(&sb[16..32]),
                            addr: read_u64(sb, 32)?,
                            size: read_u64(sb, 40)?,
                            offset: read_u32(sb, 48)?,
                            align: read_u32(sb, 52)?,
                            reloff: read_u32(sb, 56)?,
                            nreloc: read_u32(sb, 60)?,
                            flags: read_u32(sb, 64)?,
                            reserved1: read_u32(sb, 68)?,
                            reserved2: read_u32(sb, 72)?,
                            reserved3: read_u32(sb, 76)?,
                        });
                        s_off += 80;
                    }

                    segments.push(Segment64 {
                        segname,
                        vmaddr,
                        vmsize,
                        fileoff,
                        filesize,
                        maxprot,
                        initprot,
                        nsects,
                        flags,
                        sections,
                    });
                }
                LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB | LC_LOAD_UPWARD_DYLIB => {
                    if cmdsize < 24 {
                        return Err(MachOError::Malformed("dylib command too small"));
                    }
                    let name_off = read_u32(cmd_bytes, 8)? as usize;
                    let timestamp = read_u32(cmd_bytes, 12)?;
                    let current_version = read_u32(cmd_bytes, 16)?;
                    let compatibility_version = read_u32(cmd_bytes, 20)?;
                    let name = read_lc_str(cmd_bytes, name_off)?;
                    dylibs.push(DylibCommand {
                        name,
                        cmd,
                        timestamp,
                        current_version,
                        compatibility_version,
                    });
                }
                LC_ID_DYLIB => {
                    if cmdsize >= 24 {
                        let name_off = read_u32(cmd_bytes, 8)? as usize;
                        id_dylib = Some(read_lc_str(cmd_bytes, name_off)?);
                    }
                }
                LC_LOAD_DYLINKER => {
                    if cmdsize >= 12 {
                        let name_off = read_u32(cmd_bytes, 8)? as usize;
                        dylinker = Some(read_lc_str(cmd_bytes, name_off)?);
                    }
                }
                LC_RPATH => {
                    if cmdsize >= 12 {
                        let name_off = read_u32(cmd_bytes, 8)? as usize;
                        rpaths.push(read_lc_str(cmd_bytes, name_off)?);
                    }
                }
                LC_MAIN => {
                    if cmdsize < 24 {
                        return Err(MachOError::Malformed("LC_MAIN too small"));
                    }
                    let entryoff = read_u64(cmd_bytes, 8)?;
                    let stacksize = read_u64(cmd_bytes, 16)?;
                    entry_point = Some(EntryPoint::Main { entryoff, stacksize });
                }
                LC_UNIXTHREAD => {
                    if cmdsize >= 16 {
                        let flavor = read_u32(cmd_bytes, 8)?;
                        let _count = read_u32(cmd_bytes, 12)?;
                        if flavor == X86_THREAD_STATE64 && cmdsize >= 16 + 17 * 8 {
                            // rip is the 16th u64 in x86_thread_state64_t (offset 16 + 16*8 = 144)
                            let rip = read_u64(cmd_bytes, 16 + 16 * 8)?;
                            entry_point = Some(EntryPoint::UnixThread { pc: rip });
                        } else if flavor == ARM_THREAD_STATE64 && cmdsize >= 16 + 33 * 8 {
                            // pc is after x0..x28, fp, lr, sp => 32 * 8
                            let pc = read_u64(cmd_bytes, 16 + 32 * 8)?;
                            entry_point = Some(EntryPoint::UnixThread { pc });
                        }
                    }
                }
                LC_UUID => {
                    if cmdsize >= 24 {
                        let mut u = [0u8; 16];
                        u.copy_from_slice(&cmd_bytes[8..24]);
                        uuid = Some(u);
                    }
                }
                LC_BUILD_VERSION => {
                    if cmdsize >= 24 {
                        build_version = Some(BuildVersion {
                            platform: read_u32(cmd_bytes, 8)?,
                            minos: read_u32(cmd_bytes, 12)?,
                            sdk: read_u32(cmd_bytes, 16)?,
                        });
                    }
                }
                LC_SYMTAB => {
                    if cmdsize >= 24 {
                        symtab_info = Some((
                            read_u32(cmd_bytes, 8)?,
                            read_u32(cmd_bytes, 12)?,
                            read_u32(cmd_bytes, 16)?,
                            read_u32(cmd_bytes, 20)?,
                        ));
                    }
                }
                LC_DYSYMTAB => {
                    if cmdsize >= 64 {
                        indirect_info =
                            Some((read_u32(cmd_bytes, 56)?, read_u32(cmd_bytes, 60)?));
                    }
                }
                LC_DYLD_INFO | LC_DYLD_INFO_ONLY => {
                    if cmdsize >= 48 {
                        dyld_info = Some(DyldInfoData {
                            rebase_off: read_u32(cmd_bytes, 8)?,
                            rebase_size: read_u32(cmd_bytes, 12)?,
                            bind_off: read_u32(cmd_bytes, 16)?,
                            bind_size: read_u32(cmd_bytes, 20)?,
                            weak_bind_off: read_u32(cmd_bytes, 24)?,
                            weak_bind_size: read_u32(cmd_bytes, 28)?,
                            lazy_bind_off: read_u32(cmd_bytes, 32)?,
                            lazy_bind_size: read_u32(cmd_bytes, 36)?,
                            export_off: read_u32(cmd_bytes, 40)?,
                            export_size: read_u32(cmd_bytes, 44)?,
                        });
                    }
                }
                LC_DYLD_EXPORTS_TRIE => {
                    if cmdsize >= 16 {
                        exports_trie_linkedit =
                            Some((read_u32(cmd_bytes, 8)?, read_u32(cmd_bytes, 12)?));
                    }
                }
                LC_DYLD_CHAINED_FIXUPS => {
                    if cmdsize >= 16 {
                        chained_fixups_linkedit =
                            Some((read_u32(cmd_bytes, 8)?, read_u32(cmd_bytes, 12)?));
                    }
                }
                _ => {}
            }

            offset += cmdsize;
        }

        // Parse symbol table
        let mut symbols = Vec::new();
        if let Some((symoff, nsyms, stroff, strsize)) = symtab_info {
            let str_start = stroff as usize;
            let str_end = str_start.saturating_add(strsize as usize);
            if str_end <= data.len() {
                let strtab = &data[str_start..str_end];
                let sym_start = symoff as usize;
                for i in 0..(nsyms as usize) {
                    let s_off = sym_start + i * 16;
                    if s_off + 16 > data.len() {
                        break;
                    }
                    let n_strx = read_u32(data, s_off)? as usize;
                    let n_type = data[s_off + 4];
                    let n_sect = data[s_off + 5];
                    let n_desc = read_u16(data, s_off + 6)?;
                    let n_value = read_u64(data, s_off + 8)?;
                    let name = if n_strx < strtab.len() {
                        let slice = &strtab[n_strx..];
                        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                        String::from_utf8_lossy(&slice[..end]).into_owned()
                    } else {
                        String::new()
                    };
                    symbols.push(Nlist64 {
                        name,
                        n_type,
                        n_sect,
                        n_desc,
                        n_value,
                    });
                }
            }
        }

        // Parse indirect symbol table
        let mut indirect_symbols = Vec::new();
        if let Some((ind_off, n_ind)) = indirect_info {
            let start = ind_off as usize;
            for i in 0..(n_ind as usize) {
                let pos = start + i * 4;
                if pos + 4 > data.len() {
                    break;
                }
                indirect_symbols.push(read_u32(data, pos)?);
            }
        }

        // Parse dyld_info streams
        let mut rebases = Vec::new();
        let mut binds = Vec::new();
        let mut weak_binds = Vec::new();
        let mut lazy_binds = Vec::new();
        let mut exports = Vec::new();

        if let Some(ref di) = dyld_info {
            if di.rebase_size > 0 {
                let s = slice_checked(data, di.rebase_off, di.rebase_size)?;
                rebases = dyld_info::parse_rebase_opcodes(s)?;
            }
            if di.bind_size > 0 {
                let s = slice_checked(data, di.bind_off, di.bind_size)?;
                binds = dyld_info::parse_bind_opcodes(s, false, false)?;
            }
            if di.weak_bind_size > 0 {
                let s = slice_checked(data, di.weak_bind_off, di.weak_bind_size)?;
                weak_binds = dyld_info::parse_bind_opcodes(s, true, false)?;
            }
            if di.lazy_bind_size > 0 {
                let s = slice_checked(data, di.lazy_bind_off, di.lazy_bind_size)?;
                lazy_binds = dyld_info::parse_bind_opcodes(s, false, true)?;
            }
            if di.export_size > 0 {
                let s = slice_checked(data, di.export_off, di.export_size)?;
                exports = dyld_info::parse_export_trie(s)?;
            }
        }

        if let Some((off, size)) = exports_trie_linkedit {
            if size > 0 {
                let s = slice_checked(data, off, size)?;
                exports = dyld_info::parse_export_trie(s)?;
            }
        }

        let chained_fixups = if let Some((off, size)) = chained_fixups_linkedit {
            if size > 0 {
                let s = slice_checked(data, off, size)?;
                Some(chained_fixups::parse_chained_fixups(s)?)
            } else {
                None
            }
        } else {
            None
        };

        Ok(MachO {
            raw: data,
            header,
            segments,
            dylibs,
            id_dylib,
            dylinker,
            rpaths,
            entry_point,
            uuid,
            build_version,
            symbols,
            indirect_symbols,
            dyld_info,
            rebases,
            binds,
            weak_binds,
            lazy_binds,
            exports,
            chained_fixups,
        })
    }

    pub fn text_segment(&self) -> Option<&Segment64> {
        self.segments.iter().find(|s| s.segname == "__TEXT")
    }

    pub fn find_section(&self, segname: &str, sectname: &str) -> Option<&Section64> {
        self.segments
            .iter()
            .find(|s| s.segname == segname)
            .and_then(|s| s.sections.iter().find(|sec| sec.sectname == sectname))
    }

    /// Collect all imported external symbol names (from dyld_info, chained fixups, and undefined nlist).
    pub fn imported_symbols(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut push_unique = |name: &str| {
            if !name.is_empty() && !names.iter().any(|n: &String| n == name) {
                names.push(name.to_string());
            }
        };
        for b in self
            .binds
            .iter()
            .chain(self.weak_binds.iter())
            .chain(self.lazy_binds.iter())
        {
            push_unique(&b.symbol_name);
        }
        if let Some(ref cf) = self.chained_fixups {
            for imp in &cf.imports {
                push_unique(&imp.name);
            }
        }
        for sym in &self.symbols {
            if (sym.n_type & N_STAB) == 0
                && (sym.n_type & N_TYPE) == N_UNDF
                && (sym.n_type & N_EXT) != 0
            {
                push_unique(&sym.name);
            }
        }
        names
    }
}

fn slice_checked(data: &[u8], off: u32, size: u32) -> Result<&[u8], MachOError> {
    let start = off as usize;
    let end = start
        .checked_add(size as usize)
        .ok_or(MachOError::Malformed("linkedit slice overflow"))?;
    if end > data.len() {
        return Err(MachOError::UnexpectedEof("linkedit slice"));
    }
    Ok(&data[start..end])
}
