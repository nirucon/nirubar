//! The disk menu: the biggest folders in the home folder, and `nirux clean`
//! behind a confirmation step.
//!
//! Both are measured only when the panel opens, on a worker, with a time
//! cap, and kept for ten minutes: `du` over a large home is not free.
//! Cleaning is NIRUX's own `nirux clean` (package cache, old generations,
//! journal, thumbnails, old trash), in a terminal, because its root steps
//! ask for the sudo password there.

use super::{label, own, OnDemand};
use crate::module::Action;
use crate::nf;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    pub bytes: u64,
}

/// `du -x -d 1 -B1 HOME` output: the folders under `home`, biggest first.
pub fn parse_du(text: &str, home: &Path) -> Vec<Folder> {
    let mut folders: Vec<Folder> = text
        .lines()
        .filter_map(|line| {
            let (bytes, path) = line.split_once('\t')?;
            let path = PathBuf::from(path.trim_end());
            if path == home || path.parent() != Some(home) {
                return None;
            }
            Some(Folder {
                bytes: bytes.trim().parse().ok()?,
                path,
            })
        })
        .collect();
    folders.sort_by_key(|f| std::cmp::Reverse(f.bytes));
    folders
}

/// "about 1.2 GiB in all" from `nirux clean --dry-run`: the size part.
pub fn parse_clean(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("about ")?;
        let (size, _) = rest.split_once(" in all")?;
        Some(size.trim().to_string())
    })
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_dir())
}

fn measure() -> Option<Vec<Folder>> {
    let home = home()?;
    let path = home.to_string_lossy().into_owned();
    // At most 20 seconds of du; an answer that does not come in time is no
    // answer (and is not asked for again for ten minutes). du exits non-zero
    // when one folder could not be read; its other lines are still right.
    let out = crate::probe::run(
        "nice",
        &["-n", "19", "du", "-x", "-d", "1", "-B1", &path],
        &[],
        Duration::from_secs(20),
        256 * 1024,
    )?;
    let text = String::from_utf8_lossy(&out.stdout);
    Some(parse_du(&text, &home))
}

fn cleanable() -> Option<String> {
    if !super::present("nirux") {
        return None;
    }
    let out = crate::probe::run(
        "nirux",
        &["clean", "--dry-run"],
        &[],
        Duration::from_secs(30),
        64 * 1024,
    )?;
    parse_clean(&String::from_utf8_lossy(&out.stdout))
}

pub struct Probes {
    pub folders: OnDemand<Vec<Folder>>,
    pub clean: OnDemand<String>,
}

pub fn probes() -> Probes {
    let ten = Duration::from_secs(600);
    Probes {
        folders: OnDemand::new(ten, Duration::from_millis(300), measure),
        clean: OnDemand::new(ten, Duration::from_millis(300), cleanable),
    }
}

/// The confirmation is waiting (the "Clean up…" row was chosen).
pub const MEMO: &str = "disk-clean";

/// The biggest folders (open them in the file manager), then the clean-up:
/// "Clean up…" first, "Confirm" and "Cancel" after it was chosen.
pub fn rows(
    folders: Option<&[Folder]>,
    clean: Option<&str>,
    can_clean: bool,
    confirming: bool,
    clean_command: Option<(String, Vec<String>)>,
) -> Vec<Action> {
    let mut rows = Vec::new();
    if can_clean {
        if confirming {
            let mut confirm = Action::from_control(
                label(
                    nf::TRASH,
                    &match clean {
                        Some(size) => format!("Confirm: free about {size}"),
                        None => "Confirm: clean up now".to_string(),
                    },
                ),
                Some(crate::module::Control {
                    key: "disk-clean".into(),
                    command: clean_command,
                    long_lived: true,
                }),
            );
            confirm.stay = false;
            rows.push(confirm);
            rows.push(super::stay(
                label(nf::CLOSE, "Cancel"),
                "disk-cancel",
                "true",
                &[],
            ));
        } else if let Some(row) = own(
            label(
                nf::TRASH,
                &match clean {
                    Some(size) => format!("Clean up… (about {size})"),
                    None => "Clean up…".to_string(),
                },
            ),
            "disk-clean-ask",
            &["--menu", "memo", MEMO, "ask"],
            true,
        ) {
            rows.push(row);
        }
    }
    let opener = if super::present("nirufm") {
        "nirufm"
    } else {
        "xdg-open"
    };
    let mut biggest = Vec::new();
    for f in folders.unwrap_or_default().iter().take(6) {
        let name = f
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let path = f.path.to_string_lossy().into_owned();
        biggest.push(super::ui(
            label(nf::FOLDER, &format!("{name}  {}", super::size(f.bytes))),
            "disk-folder",
            opener,
            &[&path],
        ));
    }
    super::section(&mut rows, "Biggest folders in your home", biggest);
    rows
}

#[cfg(test)]
mod tests {
    use super::super::testing::{command_of, labels};
    use super::*;

    const DU: &str = "4096\t/home/u/.config\n12300000000\t/home/u/Music\n812000000\t/home/u/.cache\n2000000\t/home/u/Notes\n13200000000\t/home/u\n5\t/elsewhere/x\n";

    #[test]
    fn du_lines_are_folders_biggest_first() {
        let f = parse_du(DU, Path::new("/home/u"));
        let names: Vec<_> = f
            .iter()
            .map(|f| f.path.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "/home/u/Music",
                "/home/u/.cache",
                "/home/u/Notes",
                "/home/u/.config"
            ]
        );
        assert_eq!(f[0].bytes, 12_300_000_000);
        assert!(parse_du("garbage\n", Path::new("/home/u")).is_empty());
    }

    #[test]
    fn the_clean_plan_gives_its_total() {
        let text = "nirux clean can free:\n     1.0 GiB  package cache (apt-get clean)\n  about 1.2 GiB in all. Your own files are not touched.\nDry run: nothing was changed.\n";
        assert_eq!(parse_clean(text).as_deref(), Some("1.2 GiB"));
        assert_eq!(parse_clean("nothing"), None);
    }

    #[test]
    fn clean_up_asks_first() {
        std::env::set_var("NIRUBAR_SELF", "/usr/bin/nirubar");
        let folders = parse_du(DU, Path::new("/home/u"));
        let term = Some((
            "kitty".to_string(),
            vec!["sh".into(), "-c".into(), "nirux clean --yes".into()],
        ));
        let ask = rows(Some(&folders), Some("1.2 GiB"), true, false, term.clone());
        let l = labels(&ask);
        assert_eq!(l[0], "Clean up… (about 1.2 GiB)");
        assert_eq!(l[1], "Music  12.3 GB");
        assert_eq!(l.len(), 5);
        assert_eq!(
            command_of(&ask, "Clean up").unwrap(),
            "nirubar --menu memo disk-clean ask"
        );
        let confirm = rows(Some(&folders), Some("1.2 GiB"), true, true, term);
        let l = labels(&confirm);
        assert_eq!(l[0], "Confirm: free about 1.2 GiB");
        assert_eq!(l[1], "Cancel");
        assert_eq!(
            command_of(&confirm, "Confirm").unwrap(),
            "kitty sh -c nirux clean --yes"
        );
        // Without nirux: only the folders.
        let l = labels(&rows(Some(&folders), None, false, false, None));
        assert!(!l.iter().any(|x| x.contains("Clean")));
        assert_eq!(l.len(), 4);
        assert!(rows(None, None, false, false, None).is_empty());
    }
}
