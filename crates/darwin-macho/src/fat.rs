//! Universal / Fat Mach-O binary container support.

use crate::constants::*;
use crate::MachOError;

#[derive(Debug, Clone)]
pub struct FatArch {
    pub cpu_type: u32,
    pub cpu_subtype: u32,
    pub offset: u64,
    pub size: u64,
    pub align: u32,
}

#[derive(Debug, Clone)]
pub enum BinaryContainer<'a> {
    Thin(&'a [u8]),
    Fat(Vec<FatArch>, &'a [u8]),
}

impl<'a> BinaryContainer<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, MachOError> {
        if data.len() < 4 {
            return Err(MachOError::UnexpectedEof("magic"));
        }
        let magic_be = u32::from_be_bytes(data[0..4].try_into().unwrap());
        let magic_le = u32::from_le_bytes(data[0..4].try_into().unwrap());

        if magic_le == MH_MAGIC_64 {
            return Ok(BinaryContainer::Thin(data));
        }

        if magic_be == FAT_MAGIC {
            if data.len() < 8 {
                return Err(MachOError::UnexpectedEof("fat_header"));
            }
            let nfat = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
            let mut arches = Vec::with_capacity(nfat);
            let mut off = 8usize;
            for _ in 0..nfat {
                if off + 20 > data.len() {
                    return Err(MachOError::UnexpectedEof("fat_arch"));
                }
                let cpu_type = u32::from_be_bytes(data[off..off + 4].try_into().unwrap());
                let cpu_subtype = u32::from_be_bytes(data[off + 4..off + 8].try_into().unwrap());
                let slice_off = u32::from_be_bytes(data[off + 8..off + 12].try_into().unwrap()) as u64;
                let slice_size = u32::from_be_bytes(data[off + 12..off + 16].try_into().unwrap()) as u64;
                let align = u32::from_be_bytes(data[off + 16..off + 20].try_into().unwrap());
                off += 20;
                arches.push(FatArch {
                    cpu_type,
                    cpu_subtype,
                    offset: slice_off,
                    size: slice_size,
                    align,
                });
            }
            return Ok(BinaryContainer::Fat(arches, data));
        }

        if magic_be == FAT_MAGIC_64 {
            if data.len() < 8 {
                return Err(MachOError::UnexpectedEof("fat_header_64"));
            }
            let nfat = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
            let mut arches = Vec::with_capacity(nfat);
            let mut off = 8usize;
            for _ in 0..nfat {
                if off + 32 > data.len() {
                    return Err(MachOError::UnexpectedEof("fat_arch_64"));
                }
                let cpu_type = u32::from_be_bytes(data[off..off + 4].try_into().unwrap());
                let cpu_subtype = u32::from_be_bytes(data[off + 4..off + 8].try_into().unwrap());
                let slice_off = u64::from_be_bytes(data[off + 8..off + 16].try_into().unwrap());
                let slice_size = u64::from_be_bytes(data[off + 16..off + 24].try_into().unwrap());
                let align = u32::from_be_bytes(data[off + 24..off + 28].try_into().unwrap());
                off += 32;
                arches.push(FatArch {
                    cpu_type,
                    cpu_subtype,
                    offset: slice_off,
                    size: slice_size,
                    align,
                });
            }
            return Ok(BinaryContainer::Fat(arches, data));
        }

        Err(MachOError::InvalidMagic(magic_le))
    }

    pub fn slice_for_cpu(&self, preferred_cpu: u32) -> Result<&'a [u8], MachOError> {
        match self {
            BinaryContainer::Thin(bytes) => Ok(bytes),
            BinaryContainer::Fat(arches, bytes) => {
                let arch = arches
                    .iter()
                    .find(|a| a.cpu_type == preferred_cpu)
                    .ok_or(MachOError::ArchNotFound(preferred_cpu))?;
                let start = arch.offset as usize;
                let end = start
                    .checked_add(arch.size as usize)
                    .ok_or(MachOError::Malformed("fat slice overflow"))?;
                if end > bytes.len() {
                    return Err(MachOError::UnexpectedEof("fat slice"));
                }
                Ok(&bytes[start..end])
            }
        }
    }

    pub fn architectures(&self) -> Vec<u32> {
        match self {
            BinaryContainer::Thin(bytes) => {
                if bytes.len() >= 8 {
                    vec![u32::from_le_bytes(bytes[4..8].try_into().unwrap())]
                } else {
                    vec![]
                }
            }
            BinaryContainer::Fat(arches, _) => arches.iter().map(|a| a.cpu_type).collect(),
        }
    }
}
