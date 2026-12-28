//! The small pictures of websites. They are kept as files, so that sleeping tabs and bookmarks have
//! theirs too.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Cursor, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Color32, ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use url::{Position, Url};

use crate::engine::Waker;
use crate::platform;

/// Enough for a sharp picture at twice the normal size.
const SIZE: usize = 32;
const LARGEST: u32 = 1024;
const LARGEST_FILE: usize = 1024 * 1024;

pub struct Favicons {
    folder: PathBuf,
    /// Sites without a picture are in here as well, so that the disk is asked only once.
    loaded: RefCell<HashMap<String, Option<TextureHandle>>>,
    /// Pictures that were asked for without opening their pages.
    fetched: Option<Receiver<(String, Vec<u8>)>>,
}

impl Favicons {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            loaded: RefCell::default(),
            fetched: None,
        }
    }

    /// Asks the sites of these pages for the pictures that are missing, in the background.
    pub fn fetch<'a>(&mut self, urls: impl Iterator<Item = &'a str>, waker: Waker) {
        let mut asked = HashSet::new();
        let missing: Vec<(String, String)> = urls
            .filter(|url| {
                file_name(url)
                    .is_some_and(|name| !self.folder.join(&name).is_file() && asked.insert(name))
            })
            .filter_map(|url| Some((url.to_owned(), usual_address(url)?)))
            .collect();
        if missing.is_empty() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.fetched = Some(receiver);
        thread::spawn(move || {
            for (url, icon) in missing {
                let mut file = Limited(Vec::new());
                match platform::fetch(&icon, &mut file) {
                    Ok(()) => {
                        if sender.send((url, file.0)).is_err() {
                            return;
                        }
                        waker.wake();
                    }
                    Err(error) => log::info!("no site icon at {icon}: {error}"),
                }
            }
        });
    }

    /// Takes in the pictures that have arrived since the last call. Returns whether there were any.
    pub fn receive(&self, context: &Context) -> bool {
        let Some(fetched) = &self.fetched else {
            return false;
        };
        let mut any = false;
        for (url, bytes) in fetched.try_iter() {
            // The page may have been opened in the meantime, and its own picture is better.
            if self.get(context, &url).is_none() {
                self.set(context, &url, &bytes);
                any = true;
            }
        }
        any
    }

    pub fn get(&self, context: &Context, url: &str) -> Option<TextureId> {
        let name = file_name(url)?;
        let mut loaded = self.loaded.borrow_mut();
        if let Some(known) = loaded.get(&name) {
            return known.as_ref().map(TextureHandle::id);
        }
        let texture = fs::read(self.folder.join(&name))
            .ok()
            .and_then(|bytes| texture(context, &name, &bytes));
        let id = texture.as_ref().map(TextureHandle::id);
        loaded.insert(name, texture);
        id
    }

    /// Takes a picture, as a PNG or ICO file, from the page at `url`, and keeps it for later.
    pub fn set(&self, context: &Context, url: &str, bytes: &[u8]) {
        let Some(name) = file_name(url) else {
            return;
        };
        let Some(texture) = texture(context, &name, bytes) else {
            return;
        };
        let path = self.folder.join(&name);
        if fs::read(&path).is_ok_and(|before| before == bytes) {
            return;
        }
        let result = fs::create_dir_all(&self.folder).and_then(|()| fs::write(&path, bytes));
        if let Err(error) = result {
            log::error!("could not save a site icon: {error}");
        }
        self.loaded.borrow_mut().insert(name, Some(texture));
    }

    /// Reads the picture of a site again when it is next needed, as another window got a new one.
    pub fn forget(&self, url: &str) {
        if let Some(name) = file_name(url) {
            self.loaded.borrow_mut().remove(&name);
        }
    }

    /// Looks again for the pictures that were not there, as another window got some.
    pub fn forget_missing(&self) {
        self.loaded.borrow_mut().retain(|_, icon| icon.is_some());
    }

    /// Deletes the pictures of all other sites.
    pub fn keep_only<'a>(&self, urls: impl Iterator<Item = &'a str>) {
        let wanted: HashSet<String> = urls.filter_map(file_name).collect();
        self.loaded
            .borrow_mut()
            .retain(|name, _| wanted.contains(name));
        let Ok(files) = fs::read_dir(&self.folder) else {
            return;
        };
        for file in files.flatten() {
            let name = file.file_name();
            if !name.to_str().is_some_and(|name| wanted.contains(name))
                && let Err(error) = fs::remove_file(file.path())
            {
                log::error!("could not delete a site icon: {error}");
            }
        }
    }
}

/// Where a site has its picture unless its pages say otherwise.
fn usual_address(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| {
        let host = &url[Position::BeforeHost..Position::AfterPort];
        format!("{}://{host}/favicon.ico", url.scheme())
    })
}

/// Stops a download that is too large to be a small picture.
struct Limited(Vec<u8>);

impl Write for Limited {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.0.len() + data.len() > LARGEST_FILE {
            return Err(io::Error::other("the file is too large"));
        }
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// One file for each site. The start keeps clear of names that Windows does not allow.
fn file_name(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?.replace(['[', ']', ':'], "_");
    Some(match url.port() {
        Some(port) => format!("site-{host}_{port}.png"),
        None => format!("site-{host}.png"),
    })
}

fn texture(context: &Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    match decode(bytes, SIZE) {
        Ok(image) => Some(context.load_texture(name, image, TextureOptions::LINEAR)),
        Err(error) => {
            log::warn!("could not read the site icon {name}: {error}");
            None
        }
    }
}

/// Reads a PNG or ICO file, and makes it no larger than `size` pixels.
pub fn decode(bytes: &[u8], size: usize) -> Result<ColorImage, String> {
    // The start of every ICO file.
    if bytes.starts_with(&[0, 0, 1, 0]) {
        return decode_ico(bytes, size).map_err(|error| error.to_string());
    }
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let (width, height) = reader.info().size();
    if width > LARGEST || height > LARGEST {
        return Err(format!("{width} by {height} pixels is too large"));
    }
    let mut data = vec![0; reader.output_buffer_size().ok_or("too large")?];
    let info = reader
        .next_frame(&mut data)
        .map_err(|error| error.to_string())?;
    let pixels: Vec<Color32> = data[..info.buffer_size()]
        .chunks_exact(info.color_type.samples())
        .map(|p| match *p {
            [r, g, b, a] => Color32::from_rgba_unmultiplied(r, g, b, a),
            [r, g, b] => Color32::from_rgb(r, g, b),
            [grey, a] => Color32::from_rgba_unmultiplied(grey, grey, grey, a),
            [grey] => Color32::from_gray(grey),
            _ => Color32::TRANSPARENT,
        })
        .collect();
    Ok(shrink(&pixels, width as usize, height as usize, size))
}

/// Takes the smallest picture in the file that is large enough, or else the largest.
fn decode_ico(bytes: &[u8], size: usize) -> io::Result<ColorImage> {
    // Real files have all sorts of things in the reserved byte of an entry. Only this reader minds.
    let mut bytes = bytes.to_vec();
    let count = bytes
        .get(4..6)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    for entry in 0..usize::from(count) {
        if let Some(reserved) = bytes.get_mut(6 + entry * 16 + 3) {
            *reserved = 0;
        }
    }
    let file = ico::IconDir::read(Cursor::new(bytes))?;
    let entry = file
        .entries()
        .iter()
        .min_by_key(|entry| {
            let width = entry.width() as usize;
            // Of the same size, the one with the most colours.
            let colors = std::cmp::Reverse(entry.bits_per_pixel());
            (width < size, width.abs_diff(size), colors)
        })
        .ok_or_else(|| io::Error::other("the file is empty"))?;
    let image = entry.decode()?;
    let pixels: Vec<Color32> = image
        .rgba_data()
        .as_chunks()
        .0
        .iter()
        .map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
        .collect();
    Ok(shrink(
        &pixels,
        image.width() as usize,
        image.height() as usize,
        size,
    ))
}

/// Averages the pixels of a picture that is larger than it will ever be shown.
fn shrink(pixels: &[Color32], width: usize, height: usize, size: usize) -> ColorImage {
    let (columns, rows) = (width.min(size), height.min(size));
    let mut small = Vec::with_capacity(columns * rows);
    for row in 0..rows {
        for column in 0..columns {
            let mut sum = [0u32; 4];
            let mut count = 0;
            for y in row * height / rows..(row + 1) * height / rows {
                for x in column * width / columns..(column + 1) * width / columns {
                    for (sum, part) in sum.iter_mut().zip(pixels[y * width + x].to_array()) {
                        *sum += u32::from(part);
                    }
                    count += 1;
                }
            }
            let [r, g, b, a] = sum.map(|sum| (sum / count) as u8);
            small.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage::new([columns, rows], small)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temporary_store;

    fn picture(size: u32, color: [u8; 4]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, size, size);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&color.repeat((size * size) as usize))
            .unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn reads_and_shrinks() {
        let image = decode(&picture(48, [255, 0, 0, 255]), SIZE).unwrap();
        assert_eq!(image.size, [SIZE, SIZE]);
        assert!(image.pixels.iter().all(|pixel| *pixel == Color32::RED));
        assert_eq!(decode(&picture(16, [0; 4]), SIZE).unwrap().size, [16, 16]);
        assert!(decode(b"not a picture", SIZE).is_err());
        assert!(decode(&picture(1025, [0; 4]), SIZE).is_err());
    }

    #[test]
    fn reads_the_best_picture_of_an_ico_file() {
        let mut file = ico::IconDir::new(ico::ResourceType::Icon);
        for (size, color) in [(16, [255, 0, 0, 255]), (48, [0, 255, 0, 255]), (64, [0; 4])] {
            let data = color.repeat((size * size) as usize);
            let image = ico::IconImage::from_rgba_data(size, size, data);
            file.add_entry(ico::IconDirEntry::encode_as_bmp(&image).unwrap());
        }
        let mut bytes = Vec::new();
        file.write(&mut bytes).unwrap();
        bytes[6 + 16 + 3] = 30;
        let image = decode(&bytes, SIZE).unwrap();
        assert_eq!(image.size, [SIZE, SIZE]);
        assert!(image.pixels.iter().all(|pixel| *pixel == Color32::GREEN));
        assert!(decode(&bytes[..100], SIZE).is_err());
    }

    #[test]
    fn asks_sites_at_the_usual_address() {
        assert_eq!(
            usual_address("https://me:secret@a.example:81/b/c?d").unwrap(),
            "https://a.example:81/favicon.ico"
        );
        assert_eq!(usual_address("file:///c:/a.html"), None);
        let mut file = Limited(Vec::new());
        assert!(file.write_all(&[0; LARGEST_FILE]).is_ok());
        assert!(file.write_all(&[0]).is_err());
    }

    #[test]
    fn remembers_pictures_by_site() {
        let context = Context::default();
        let folder = temporary_store("favicons").path("icons");
        let icons = Favicons::new(folder.clone());
        let picture = picture(16, [1, 2, 3, 255]);
        icons.set(&context, "https://a.example/page", &picture);
        icons.set(&context, "https://b.example/", &picture);
        assert!(icons.get(&context, "https://a.example/other").is_some());

        let icons = Favicons::new(folder);
        assert!(icons.get(&context, "https://a.example/").is_some());
        assert!(icons.get(&context, "https://c.example/").is_none());
        icons.keep_only(["https://b.example/x"].into_iter());
        assert!(icons.get(&context, "https://a.example/").is_none());
        assert!(icons.get(&context, "https://b.example/").is_some());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("https://con/").unwrap(), "site-con.png");
        assert_eq!(file_name("http://[::1]:80/").unwrap(), "site-___1_.png");
        assert_eq!(
            file_name("http://localhost:81/").unwrap(),
            "site-localhost_81.png"
        );
        assert_eq!(file_name("about:blank"), None);
    }
}
