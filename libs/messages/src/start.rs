// SPDX-License-Identifier: MIT OR Apache-2.0

//! What the kernel gives to the launcher at the start.
//!
//! The launcher finds each access at a fixed index. The access [`INFO`] is one
//! page with an [`Info`]: the list of files, the form of the screen and the
//! command line of the kernel.

use core::str;

use crate::call::Index;

/// The start right.
pub const START_RIGHT: Index = index(0);
/// The device right.
pub const DEVICE_RIGHT: Index = index(1);
/// The log right.
pub const LOG_RIGHT: Index = index(2);
/// The page with the [`Info`], only to read.
pub const INFO: Index = index(3);
/// The memory of the screen. Without a screen, this place is empty.
pub const SCREEN: Index = index(4);
/// The memory with the first file of the start image, only to read. The next
/// files have the next numbers.
pub const FIRST_FILE: Index = index(5);

/// The size of the page with the [`Info`] in bytes.
pub const INFO_SIZE: usize = 4096;
/// The largest number of files in the start image.
pub const FILES: usize = 32;
/// The largest name of a file in bytes.
pub const NAME_SIZE: usize = 56;
/// The largest command line in bytes.
pub const COMMAND_LINE_SIZE: usize = 1024;

/// The places of the parts in the page, in bytes.
const SCREEN_PLACE: usize = 0;
const LINE_PLACE: usize = 64;
const LINE_SIZE_PLACE: usize = 56;
const FILES_PLACE: usize = 2048;
/// The name of a file and its size.
const FILE_SIZE: usize = NAME_SIZE + 8;

/// Returns the index that comes `steps` after the first one.
const fn index(steps: u8) -> Index {
    Index::FIRST.after(steps)
}

/// The form of the screen memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The number of points in one line.
    pub width: u64,
    /// The number of lines.
    pub height: u64,
    /// The distance between two lines in bytes.
    pub pitch: u64,
    /// The distance in bytes from the start of the memory to the first point.
    pub offset: u64,
    /// The number of bits for one point.
    pub bits: u8,
    /// The position of the lowest bit of red, green and blue.
    pub colors: [u8; 3],
}

/// One file of the start image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File<'text> {
    /// The name, from 1 to [`NAME_SIZE`] bytes.
    pub name: &'text str,
    /// The size in bytes.
    pub size: u64,
}

/// The kernel cannot give this to the launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoError {
    /// There are too many files, or a text is too long.
    TooLarge,
    /// A file has no name.
    NoName,
}

/// The page with the information for the launcher.
#[derive(Clone, Copy, Debug)]
pub struct Info<'page>(&'page [u8; INFO_SIZE]);

impl<'page> Info<'page> {
    /// Reads a page that [`write()`] filled.
    #[must_use]
    pub const fn new(page: &'page [u8; INFO_SIZE]) -> Self {
        Self(page)
    }

    /// Returns the form of the screen, when there is one.
    #[must_use]
    pub fn screen(self) -> Option<Screen> {
        let word = |number: usize| self.number(SCREEN_PLACE.wrapping_add(number.wrapping_mul(8)));
        let [bits, red, green, blue, ..] = word(4)?.to_le_bytes();
        let screen = Screen {
            width: word(0)?,
            height: word(1)?,
            pitch: word(2)?,
            offset: word(3)?,
            bits,
            colors: [red, green, blue],
        };
        (screen.width != 0).then_some(screen)
    }

    /// Returns the command line of the kernel.
    #[must_use]
    pub fn command_line(self) -> &'page str {
        let size = self.number(LINE_SIZE_PLACE).unwrap_or(0);
        let size = usize::try_from(size).unwrap_or(0);
        self.text(LINE_PLACE, size)
    }

    /// Returns each file with the index of the access to its memory.
    pub fn files(self) -> impl Iterator<Item = (Index, File<'page>)> {
        (0..FILES).map_while(move |number| {
            let place = FILES_PLACE.checked_add(number.checked_mul(FILE_SIZE)?)?;
            let name = self.text(place, NAME_SIZE).trim_end_matches('\0');
            if name.is_empty() {
                return None;
            }
            let size = self.number(place.checked_add(NAME_SIZE)?)?;
            let index = FIRST_FILE.after(u8::try_from(number).ok()?);
            Some((index, File { name, size }))
        })
    }

    fn number(self, place: usize) -> Option<u64> {
        let bytes = self.0.get(place..)?.first_chunk()?;
        Some(u64::from_le_bytes(*bytes))
    }

    fn text(self, place: usize, size: usize) -> &'page str {
        let bytes = place
            .checked_add(size)
            .and_then(|end| self.0.get(place..end));
        str::from_utf8(bytes.unwrap_or_default()).unwrap_or_default()
    }
}

/// Fills the page for the launcher.
///
/// # Errors
///
/// Returns an error when the command line, a name or the number of files is too
/// large, or when a name is empty.
pub fn write<'text>(
    page: &mut [u8; INFO_SIZE],
    screen: Option<Screen>,
    command_line: &str,
    files: impl IntoIterator<Item = File<'text>>,
) -> Result<(), InfoError> {
    page.fill(0);
    if let Some(screen) = screen {
        let [red, green, blue] = screen.colors;
        let form = [screen.bits, red, green, blue, 0, 0, 0, 0];
        let numbers = [
            screen.width,
            screen.height,
            screen.pitch,
            screen.offset,
            u64::from_le_bytes(form),
        ];
        for (place, number) in (SCREEN_PLACE..).step_by(8).zip(numbers) {
            put(page, place, &number.to_le_bytes())?;
        }
    }
    if command_line.len() > COMMAND_LINE_SIZE {
        return Err(InfoError::TooLarge);
    }
    let size = u64::try_from(command_line.len()).map_err(|_| InfoError::TooLarge)?;
    put(page, LINE_SIZE_PLACE, &size.to_le_bytes())?;
    put(page, LINE_PLACE, command_line.as_bytes())?;
    let mut places = (FILES_PLACE..).step_by(FILE_SIZE).take(FILES);
    for file in files {
        if file.name.is_empty() {
            return Err(InfoError::NoName);
        }
        if file.name.len() > NAME_SIZE {
            return Err(InfoError::TooLarge);
        }
        let place = places.next().ok_or(InfoError::TooLarge)?;
        put(page, place, file.name.as_bytes())?;
        let place = place.checked_add(NAME_SIZE).ok_or(InfoError::TooLarge)?;
        put(page, place, &file.size.to_le_bytes())?;
    }
    Ok(())
}

fn put(page: &mut [u8], place: usize, bytes: &[u8]) -> Result<(), InfoError> {
    let target = page.get_mut(place..).ok_or(InfoError::TooLarge)?;
    target
        .get_mut(..bytes.len())
        .ok_or(InfoError::TooLarge)?
        .copy_from_slice(bytes);
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::string::String;
    use alloc::vec::Vec;

    use super::{File, INFO_SIZE, Info, InfoError, Screen, write};

    const SCREEN: Screen = Screen {
        width: 1280,
        height: 800,
        pitch: 5120,
        offset: 16,
        bits: 32,
        colors: [16, 8, 0],
    };

    #[test]
    fn launcher_reads_what_the_kernel_wrote() {
        let files = [
            File {
                name: "launcher",
                size: 5000,
            },
            File {
                name: "a-name-with-56-bytes-56789012345678901234567890123456789",
                size: 1,
            },
        ];
        let mut page = [0xff; INFO_SIZE];
        write(&mut page, Some(SCREEN), "test=µ", files).unwrap();

        let info = Info::new(&page);
        assert_eq!(info.screen(), Some(SCREEN));
        assert_eq!(info.command_line(), "test=µ");
        let read: Vec<_> = info.files().collect();
        let indexes: Vec<_> = read.iter().map(|(index, _)| index.number()).collect();
        assert_eq!(indexes, [6, 7]);
        assert!(read.iter().map(|(_, file)| *file).eq(files));
    }

    #[test]
    fn page_can_have_no_screen_no_line_and_no_file() {
        let mut page = [0xff; INFO_SIZE];
        write(&mut page, None, "", []).unwrap();

        let info = Info::new(&page);
        assert_eq!(info.screen(), None);
        assert_eq!(info.command_line(), "");
        assert_eq!(info.files().count(), 0);
    }

    #[test]
    fn largest_values_have_a_place_and_larger_ones_are_refused() {
        let mut page = [0; INFO_SIZE];
        let line = "x".repeat(1024);
        let file = File {
            name: "file",
            size: u64::MAX,
        };
        write(&mut page, Some(SCREEN), &line, [file; 32]).unwrap();
        let info = Info::new(&page);
        assert_eq!(info.screen(), Some(SCREEN));
        assert_eq!(info.command_line(), line);
        assert_eq!(info.files().count(), 32);
        assert!(info.files().all(|(_, other)| other == file));

        let too_many = write(&mut page, None, "", [file; 33]);
        assert_eq!(too_many, Err(InfoError::TooLarge));
        assert_eq!(
            write(&mut page, None, &(line + "x"), []),
            Err(InfoError::TooLarge)
        );
        for (name, error) in [
            (String::new(), InfoError::NoName),
            ("x".repeat(57), InfoError::TooLarge),
        ] {
            let file = File {
                name: &name,
                size: 0,
            };
            assert_eq!(write(&mut page, None, "", [file]), Err(error));
        }
    }
}
