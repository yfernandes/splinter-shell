//! Directory listing for `fs.list`. Plain blocking code: the service runs it with
//! `spawn_blocking`, never on the services thread.
//!
//! Matches zig-shell's scanner: entries sorted by full path (bytes), the filter applies to what is
//! reported but never stops the walk from entering a directory, symlinks are followed for the type
//! and size, and sockets, fifos and device nodes are left out. The MIME type is always absent,
//! as zig-shell never filled it in.
//!
//! What zig-shell did not handle, because a shell must survive any directory a user points it at:
//!
//! - **Symlink loops.** A link to a directory is listed and entered, unless it leads back to a
//!   directory on the way down.
//! - **Anything unreadable or vanishing.** An entry that can't be read or disappears between the
//!   directory read and its `stat` is skipped, and so is a directory that can't be opened. The
//!   rest of the listing is unaffected.
//! - **Names that aren't UTF-8** can't be put into a JSON string without changing them into a
//!   path that doesn't exist, so such entries (and what is below them) are skipped.
//! - **Huge trees.** A listing stops at [`Limits::max_entries`] entries and [`Limits::max_depth`]
//!   levels, and can be cancelled between entries.

use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use splinter_ipc::schema::fs::FsEntry;

/// What a listing may cost.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Entries reported, not counting those the filter hides. The rest of the tree is not read.
    pub max_entries: usize,
    /// Directory levels below the root that are entered.
    pub max_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_depth: 64,
        }
    }
}

const IMAGE_EXTENSIONS: [&str; 9] = [
    ".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif", ".bmp", ".tiff", ".svg",
];

/// Whether `name` ends in an image extension, ignoring case.
pub fn is_image_ext(name: &str) -> bool {
    let name = name.as_bytes();
    IMAGE_EXTENSIONS.iter().any(|ext| {
        name.len() >= ext.len()
            && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext.as_bytes())
    })
}

/// Which entries a listing reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Images,
    Dirs,
}

impl Filter {
    /// `images` and `dirs`; anything else, or nothing, is `All`, as zig-shell.
    pub fn parse(filter: Option<&str>) -> Self {
        match filter {
            Some("images") => Self::Images,
            Some("dirs") => Self::Dirs,
            _ => Self::All,
        }
    }
}

/// A listing and whether it was cut short.
#[derive(Debug)]
pub struct Listing {
    pub entries: Vec<FsEntry>,
    /// A limit was hit or the listing was cancelled.
    pub incomplete: bool,
}

/// Lists `root`. A root that can't be read gives an empty listing, as zig-shell.
pub fn list(
    root: &Path,
    recursive: bool,
    filter: Filter,
    limits: Limits,
    cancel: &AtomicBool,
) -> Listing {
    let mut walk = Walk {
        recursive,
        filter,
        limits,
        cancel,
        entries: Vec::new(),
        incomplete: false,
        ancestors: Vec::new(),
    };
    if let Ok(meta) = fs::metadata(root) {
        walk.ancestors.push(identity(&meta));
        walk.dir(root, "", 0);
    }
    let mut entries = walk.entries;
    entries.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    Listing {
        entries,
        incomplete: walk.incomplete,
    }
}

/// Two directories are the same one when device and inode are.
type Identity = (u64, u64);

fn identity(meta: &Metadata) -> Identity {
    (meta.dev(), meta.ino())
}

struct Walk<'a> {
    recursive: bool,
    filter: Filter,
    limits: Limits,
    cancel: &'a AtomicBool,
    entries: Vec<FsEntry>,
    incomplete: bool,
    /// The directories from the root down to the one being read.
    ancestors: Vec<Identity>,
}

impl Walk<'_> {
    /// Reads `dir`, whose path relative to the root is `rel` (empty for the root itself).
    fn dir(&mut self, dir: &Path, rel: &str, depth: usize) {
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        for item in read {
            if self.cancel.load(Ordering::Relaxed) || self.entries.len() >= self.limits.max_entries
            {
                self.incomplete = true;
                return;
            }
            let Ok(item) = item else { continue };
            let file_name = item.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            let Ok(file_type) = item.file_type() else {
                continue;
            };
            // `is_dir` and the size of what a link points to; a dangling link is skipped.
            let (is_dir, size, link_target) = if file_type.is_symlink() {
                match fs::metadata(item.path()) {
                    Ok(meta) if meta.is_dir() => (true, 0, Some(identity(&meta))),
                    Ok(meta) if meta.is_file() => (false, size_of(&meta), None),
                    _ => continue,
                }
            } else if file_type.is_dir() {
                (true, 0, None)
            } else if file_type.is_file() {
                match item.metadata() {
                    Ok(meta) => (false, size_of(&meta), None),
                    Err(_) => continue,
                }
            } else {
                // Sockets, fifos and device nodes.
                continue;
            };

            let path = item.path();
            let Some(path_str) = path.to_str() else {
                continue;
            };
            let relative = if rel.is_empty() {
                name.to_owned()
            } else {
                format!("{rel}/{name}")
            };
            let is_image = !is_dir && is_image_ext(name);
            let shown = match self.filter {
                Filter::All => true,
                Filter::Images => is_image,
                Filter::Dirs => is_dir,
            };
            if shown {
                self.entries.push(FsEntry {
                    path: path_str.to_owned(),
                    name: name.to_owned(),
                    is_dir,
                    is_image,
                    size,
                    relative_path: relative.clone(),
                    mime_type: None,
                });
            }
            if is_dir && self.recursive {
                self.enter(&path, &relative, depth + 1, link_target);
            }
        }
    }

    /// Descends into `path`, unless it is too deep or leads back to a directory above it.
    fn enter(&mut self, path: &Path, rel: &str, depth: usize, link_target: Option<Identity>) {
        if depth > self.limits.max_depth {
            self.incomplete = true;
            return;
        }
        // A real directory is looked up too, so that a link further down can find it.
        let id = match link_target {
            Some(id) => id,
            None => match fs::symlink_metadata(path) {
                Ok(meta) => identity(&meta),
                Err(_) => return,
            },
        };
        if self.ancestors.contains(&id) {
            return;
        }
        self.ancestors.push(id);
        self.dir(path, rel, depth);
        self.ancestors.pop();
    }
}

fn size_of(meta: &Metadata) -> i64 {
    i64::try_from(meta.len()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU64;

    use super::*;

    #[test]
    fn known_image_extensions() {
        for name in [
            "photo.jpg",
            "PHOTO.JPG",
            "wallpaper.PNG",
            "anim.gif",
            "icon.svg",
            "art.webp",
            "art.avif",
            "img.bmp",
            "scan.tiff",
            "photo.jpeg",
        ] {
            assert!(is_image_ext(name), "{name}");
        }
    }

    #[test]
    fn other_names_are_not_images() {
        for name in [
            "document.pdf",
            "video.mp4",
            "script.sh",
            "",
            "jpg",
            ".jpg.bak",
        ] {
            assert!(!is_image_ext(name), "{name}");
        }
    }

    #[test]
    fn filter_parsing() {
        assert_eq!(Filter::parse(Some("all")), Filter::All);
        assert_eq!(Filter::parse(Some("images")), Filter::Images);
        assert_eq!(Filter::parse(Some("dirs")), Filter::Dirs);
        assert_eq!(Filter::parse(Some("unknown")), Filter::All);
        assert_eq!(Filter::parse(Some("")), Filter::All);
        assert_eq!(Filter::parse(None), Filter::All);
    }

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("splinter-fs-list-test-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }

        fn file(&self, rel: &str, bytes: usize) {
            let path = self.path(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![b'x'; bytes]).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // A test may leave a directory unreadable.
            if let Ok(read) = fs::read_dir(&self.0) {
                for item in read.flatten() {
                    let _ = fs::set_permissions(item.path(), fs::Permissions::from_mode(0o755));
                }
            }
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn run(dir: &TempDir, recursive: bool, filter: Filter) -> Listing {
        list(
            &dir.0,
            recursive,
            filter,
            Limits::default(),
            &AtomicBool::new(false),
        )
    }

    fn relative(listing: &Listing) -> Vec<&str> {
        listing
            .entries
            .iter()
            .map(|entry| entry.relative_path.as_str())
            .collect()
    }

    #[test]
    fn a_flat_listing_has_sizes_flags_and_no_mime_type() {
        let dir = TempDir::new();
        dir.file("b.png", 12);
        dir.file("a.txt", 3);
        fs::create_dir(dir.path("sub")).unwrap();
        dir.file("sub/inner.jpg", 1);

        let listing = run(&dir, false, Filter::All);
        assert!(!listing.incomplete);
        assert_eq!(relative(&listing), ["a.txt", "b.png", "sub"]);
        let [a, b, sub] = &listing.entries[..] else {
            panic!("{:?}", listing.entries)
        };
        assert_eq!(a.path, dir.path("a.txt").to_str().unwrap());
        assert_eq!(a.name, "a.txt");
        assert_eq!((a.is_dir, a.is_image, a.size), (false, false, 3));
        assert_eq!((b.is_dir, b.is_image, b.size), (false, true, 12));
        assert_eq!((sub.is_dir, sub.is_image, sub.size), (true, false, 0));
        assert!(
            listing
                .entries
                .iter()
                .all(|entry| entry.mime_type.is_none())
        );
    }

    #[test]
    fn recursion_gives_relative_paths_sorted_by_full_path() {
        let dir = TempDir::new();
        dir.file("z.png", 1);
        dir.file("sub/deep/c.png", 1);
        dir.file("sub/b.png", 1);
        dir.file("a.png", 1);

        let listing = run(&dir, true, Filter::All);
        assert_eq!(
            relative(&listing),
            [
                "a.png",
                "sub",
                "sub/b.png",
                "sub/deep",
                "sub/deep/c.png",
                "z.png"
            ]
        );
        assert_eq!(listing.entries[4].name, "c.png");
    }

    #[test]
    fn the_filter_hides_entries_but_not_what_is_below_them() {
        let dir = TempDir::new();
        dir.file("notes.txt", 1);
        dir.file("pics/one.PNG", 1);
        dir.file("pics/two.txt", 1);

        assert_eq!(relative(&run(&dir, true, Filter::Images)), ["pics/one.PNG"]);
        assert_eq!(relative(&run(&dir, true, Filter::Dirs)), ["pics"]);
        // Without recursion the images below `pics` are not looked at.
        assert!(run(&dir, false, Filter::Images).entries.is_empty());
    }

    #[test]
    fn a_missing_root_is_an_empty_listing() {
        let dir = TempDir::new();
        let listing = list(
            &dir.path("nope"),
            true,
            Filter::All,
            Limits::default(),
            &AtomicBool::new(false),
        );
        assert!(listing.entries.is_empty());
        assert!(!listing.incomplete);
    }

    #[test]
    fn links_are_followed_for_type_and_size_and_dangling_ones_skipped() {
        let dir = TempDir::new();
        dir.file("real/file.png", 7);
        symlink(dir.path("real"), dir.path("dirlink")).unwrap();
        symlink(dir.path("real/file.png"), dir.path("filelink.png")).unwrap();
        symlink(dir.path("gone"), dir.path("dangling")).unwrap();

        let listing = run(&dir, false, Filter::All);
        assert_eq!(relative(&listing), ["dirlink", "filelink.png", "real"]);
        assert!(listing.entries[0].is_dir);
        assert_eq!(listing.entries[1].size, 7);
        assert!(listing.entries[1].is_image);
    }

    #[test]
    fn a_symlink_loop_ends_and_is_still_listed() {
        let dir = TempDir::new();
        dir.file("a/b/leaf.txt", 1);
        // Back to the root, and to a directory in the middle of the way down.
        symlink(&dir.0, dir.path("a/b/to_root")).unwrap();
        symlink(dir.path("a"), dir.path("a/b/to_a")).unwrap();
        // Two links that point at each other are dangling.
        symlink(dir.path("two"), dir.path("one")).unwrap();
        symlink(dir.path("one"), dir.path("two")).unwrap();

        let listing = run(&dir, true, Filter::All);
        assert!(!listing.incomplete);
        assert_eq!(
            relative(&listing),
            ["a", "a/b", "a/b/leaf.txt", "a/b/to_a", "a/b/to_root"]
        );
    }

    #[test]
    fn a_link_to_a_directory_elsewhere_is_entered() {
        let dir = TempDir::new();
        dir.file("outside/pic.png", 1);
        dir.file("root/other.txt", 1);
        symlink(dir.path("outside"), dir.path("root/linked")).unwrap();

        let listing = list(
            &dir.path("root"),
            true,
            Filter::All,
            Limits::default(),
            &AtomicBool::new(false),
        );
        assert_eq!(
            relative(&listing),
            ["linked", "linked/pic.png", "other.txt"]
        );
    }

    #[test]
    fn an_unreadable_directory_does_not_fail_the_listing() {
        let dir = TempDir::new();
        dir.file("open/a.txt", 1);
        dir.file("locked/secret.txt", 1);
        fs::set_permissions(dir.path("locked"), fs::Permissions::from_mode(0o000)).unwrap();

        let listing = run(&dir, true, Filter::All);
        // Skip when the process can read it anyway (root).
        if fs::read_dir(dir.path("locked")).is_err() {
            assert_eq!(relative(&listing), ["locked", "open", "open/a.txt"]);
        }
    }

    #[test]
    fn names_that_are_not_utf8_are_skipped_with_what_is_below_them() {
        let dir = TempDir::new();
        dir.file("fine.txt", 1);
        let bad = OsStr::from_bytes(b"bad-\xff-name");
        fs::create_dir(dir.0.join(bad)).unwrap();
        fs::write(dir.0.join(bad).join("inside.txt"), b"x").unwrap();
        fs::write(dir.0.join(OsStr::from_bytes(b"bad-\xfe.png")), b"x").unwrap();

        let listing = run(&dir, true, Filter::All);
        assert_eq!(relative(&listing), ["fine.txt"]);
    }

    #[test]
    fn sockets_and_fifos_are_left_out() {
        let dir = TempDir::new();
        dir.file("a.txt", 1);
        std::os::unix::net::UnixListener::bind(dir.path("sock")).unwrap();

        assert_eq!(relative(&run(&dir, false, Filter::All)), ["a.txt"]);
    }

    #[test]
    fn the_entry_limit_cuts_the_listing_short() {
        let dir = TempDir::new();
        for n in 0..20 {
            dir.file(&format!("f{n:02}.txt"), 1);
        }
        let limits = Limits {
            max_entries: 5,
            max_depth: 64,
        };
        let listing = list(&dir.0, true, Filter::All, limits, &AtomicBool::new(false));
        assert_eq!(listing.entries.len(), 5);
        assert!(listing.incomplete);
    }

    #[test]
    fn the_depth_limit_stops_the_descent() {
        let dir = TempDir::new();
        dir.file("a/b/c/d.txt", 1);
        let limits = Limits {
            max_entries: 100,
            max_depth: 2,
        };
        let listing = list(&dir.0, true, Filter::All, limits, &AtomicBool::new(false));
        assert_eq!(relative(&listing), ["a", "a/b", "a/b/c"]);
        assert!(listing.incomplete);
    }

    #[test]
    fn a_cancelled_listing_stops() {
        let dir = TempDir::new();
        dir.file("a.txt", 1);
        let listing = list(
            &dir.0,
            true,
            Filter::All,
            Limits::default(),
            &AtomicBool::new(true),
        );
        assert!(listing.entries.is_empty());
        assert!(listing.incomplete);
    }

    /// Timing of a large tree: `cargo test -p splinter-services fs::list::tests::big -- --ignored --nocapture`.
    #[test]
    #[ignore = "writes 50,000 files"]
    fn big_tree_timing() {
        let dir = TempDir::new();
        for d in 0..50 {
            let sub = dir.path(&format!("d{d:02}"));
            fs::create_dir(&sub).unwrap();
            for f in 0..1000 {
                fs::write(sub.join(format!("file{f:04}.png")), b"x").unwrap();
            }
        }
        for _ in 0..3 {
            let start = std::time::Instant::now();
            let listing = run(&dir, true, Filter::All);
            println!("{} entries in {:?}", listing.entries.len(), start.elapsed());
        }
    }
}
