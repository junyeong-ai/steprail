//! Pictures of a commit, taken by the repository's pictures command, checked before anything
//! leaves the machine, and compared with the pictures of the base commit.
//!
//! The pictures command runs outside the sandbox, and at a step commit it runs code the agent may
//! have changed. So a listed file is taken only when it is a regular file inside the evidence
//! directory, reached through no symbolic link, no larger than [`MAX_PICTURE_BYTES`], and a PNG,
//! JPEG or WebP image by its bytes. A file that is not a picture is never uploaded as one. This
//! does not bound what such code can do outside the sandbox, which the sandbox decision accepts.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use steprail_contract::{ManifestError, PictureManifest, PicturesCommand};

use crate::base_commit::Base;
use crate::git::Git;
use crate::output;
use crate::setup::{self, SetupError};
use crate::sha256;
use crate::timeout::{Failed, run_bounded};

/// The largest image taken.
const MAX_PICTURE_BYTES: u64 = 10 * 1024 * 1024;

/// Where the base commit's pictures are kept, under the repository's common git directory.
const CACHE: &str = "steprail/pictures";

/// An image format a step report shows, known by the file's first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            Some(Self::Jpeg)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else {
            None
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

/// One picture, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Taken {
    pub(crate) place: String,
    pub(crate) state: String,
    /// The SHA-256 of the image, in hex, which tells two pictures apart.
    pub(crate) sha256: String,
    format: Format,
    /// The image, in the evidence directory it was taken into.
    path: PathBuf,
}

/// Which commit pictures are of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Base,
    Step,
}

/// Why there are no pictures of one side to compare.
#[derive(Debug)]
pub(crate) struct Unpictured {
    side: Side,
    reason: Reason,
    /// The end of what the command that failed printed, for the agent only.
    output: Option<String>,
}

#[derive(Debug)]
enum Reason {
    Setup { run: String, failed: Failed },
    Command(Failed),
    Manifest(String),
    File { file: String, problem: String },
    Io(String),
}

impl Unpictured {
    fn new(side: Side, reason: Reason) -> Self {
        Self {
            side,
            reason,
            output: None,
        }
    }

    pub(crate) fn io(side: Side, error: impl fmt::Display) -> Self {
        Self::new(side, Reason::Io(error.to_string()))
    }

    /// As a step report says it, without the output, which may hold secrets.
    pub(crate) fn in_korean(&self) -> String {
        let commit = match self.side {
            Side::Base => "기준 커밋",
            Side::Step => "단계 커밋",
        };
        match &self.reason {
            Reason::Setup { failed, .. } => format!(
                "기준 커밋의 임시 worktree에서 준비 명령이 {} 사진을 찍지 못했습니다.",
                failed.in_korean()
            ),
            Reason::Command(failed) => format!(
                "사진 명령이 {commit}에서 {} 사진을 찍지 못했습니다.",
                failed.in_korean()
            ),
            Reason::Manifest(_) => {
                format!("{commit}의 사진 목록 `pictures.json`이 잘못되어 사진을 쓰지 않았습니다.")
            }
            Reason::File { .. } => format!(
                "{commit}의 사진 목록에 증거 폴더 안의 이미지가 아닌 파일이 있어 사진을 쓰지 않았습니다."
            ),
            Reason::Io(_) => format!("{commit}의 사진을 다루지 못했습니다."),
        }
    }
}

/// As the agent reads it, with the output of the command that failed.
impl fmt::Display for Unpictured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let commit = match self.side {
            Side::Base => "the base commit",
            Side::Step => "the step commit",
        };
        match &self.reason {
            Reason::Setup { run, failed } => write!(
                f,
                "no pictures of {commit}: setup command `{run}` in its temporary worktree {failed}"
            )?,
            Reason::Command(failed) => {
                write!(f, "no pictures of {commit}: the pictures command {failed}")?;
            }
            Reason::Manifest(problem) => write!(
                f,
                "no pictures of {commit}: {} is not usable: {problem}",
                PictureManifest::FILE
            )?,
            Reason::File { file, problem } => {
                write!(f, "no pictures of {commit}: listed file `{file}` {problem}")?;
            }
            Reason::Io(error) => write!(f, "no pictures of {commit}: {error}")?,
        }
        if let Some(output) = &self.output {
            write!(f, "\nIts output:\n{}", output.trim_end())?;
        }
        Ok(())
    }
}

/// Runs `command` at `worktree`, which holds the commit to picture, writing into `dir`, which it
/// creates, and checks what the command lists.
pub(crate) fn take(
    command: &PicturesCommand,
    worktree: &Path,
    dir: &Path,
    side: Side,
) -> Result<Vec<Taken>, Unpictured> {
    fs::create_dir_all(dir).map_err(|error| Unpictured::io(side, error))?;
    let mut log = tempfile::tempfile().map_err(|error| Unpictured::io(side, error))?;
    let output = |log: &fs::File| log.try_clone().map_err(|error| Unpictured::io(side, error));
    let ran = run_bounded(
        Command::new("sh")
            .arg("-c")
            .arg(command.run.as_ref())
            .current_dir(worktree)
            .env(PictureManifest::DIR_VARIABLE, dir)
            .stdin(Stdio::null())
            .stdout(output(&log)?)
            .stderr(output(&log)?),
        command.timeout,
    )
    .map_err(|error| Unpictured::io(side, error))?;
    if let Err(failed) = ran {
        return Err(Unpictured {
            side,
            reason: Reason::Command(failed),
            output: Some(tail(&mut log)),
        });
    }
    read(dir, side)
}

/// The base commit's pictures: the ones kept for it, or else taken in a temporary worktree of the
/// base commit after its setup commands, and then kept. They are kept in the repository's common
/// git directory under the base commit, since the same command at the same commit takes the same
/// pictures; without them, they are taken again.
pub(crate) fn of_base(
    git: &Git,
    base: &Base,
    command: &PicturesCommand,
) -> Result<Vec<Taken>, Unpictured> {
    let side = Side::Base;
    let kept = git
        .common_dir()
        .map_err(|error| Unpictured::io(side, error))?
        .join(CACHE);
    let cached = kept.join(base.commit.to_string());
    if cached.is_dir() {
        return read(&cached, side);
    }
    fs::create_dir_all(&kept).map_err(|error| Unpictured::io(side, error))?;
    let scratch = tempfile::tempdir().map_err(|error| Unpictured::io(side, error))?;
    let tree = scratch.path().join("tree");
    git.add_worktree(&tree, &base.commit)
        .map_err(|error| Unpictured::io(side, error))?;
    let taken = take_in_worktree(command, base, &tree, scratch.path(), &kept);
    if let Err(error) = git.remove_worktree(&tree) {
        eprintln!(
            "steprail: the temporary worktree {} stays: {error}",
            tree.display()
        );
    }
    let taking = taken?;
    match fs::rename(&taking, &cached) {
        Ok(()) => {}
        // Another step tools process kept the same commit's pictures first.
        Err(_) if cached.is_dir() => {
            let _ = fs::remove_dir_all(&taking);
        }
        Err(error) => return Err(Unpictured::io(side, error)),
    }
    read(&cached, side)
}

/// Prepares the temporary worktree of the base commit and pictures it into a new directory beside
/// the kept ones, so a finished set is moved into place whole.
fn take_in_worktree(
    command: &PicturesCommand,
    base: &Base,
    tree: &Path,
    scratch: &Path,
    kept: &Path,
) -> Result<PathBuf, Unpictured> {
    let side = Side::Base;
    let setup_log = scratch.join("setup.log");
    let commands = base
        .contract
        .as_ref()
        .map_or(&[][..], |contract| &contract.setup);
    setup::run(tree, &setup_log, commands).map_err(|error| match error {
        SetupError::Failed { run, failed } => Unpictured {
            side,
            reason: Reason::Setup { run, failed },
            output: Some(output::tail(&fs::read(&setup_log).unwrap_or_default())),
        },
        SetupError::Io(error) => Unpictured::io(side, error),
    })?;
    let taking = tempfile::Builder::new()
        .prefix(".taking-")
        .tempdir_in(kept)
        .map_err(|error| Unpictured::io(side, error))?
        .keep();
    take(command, tree, &taking, side).inspect_err(|_| {
        let _ = fs::remove_dir_all(&taking);
    })?;
    Ok(taking)
}

/// Reads and checks what a pictures command left in `dir`.
fn read(dir: &Path, side: Side) -> Result<Vec<Taken>, Unpictured> {
    let manifest = regular_file(dir, PictureManifest::FILE)
        .and_then(|(_, bytes)| String::from_utf8(bytes).map_err(|_| "is not UTF-8".to_owned()))
        .map_err(|problem| {
            Unpictured::new(
                side,
                Reason::Manifest(format!("{} {problem}", PictureManifest::FILE)),
            )
        })?;
    let manifest = PictureManifest::parse(&manifest).map_err(|error| {
        let problem = match error {
            ManifestError::Json(error) => error.to_string(),
            ManifestError::Invalid(problems) => problems.join("; "),
        };
        Unpictured::new(side, Reason::Manifest(problem))
    })?;
    manifest
        .pictures
        .into_iter()
        .map(|picture| {
            let refused = |problem: String| {
                Unpictured::new(
                    side,
                    Reason::File {
                        file: picture.file.clone(),
                        problem,
                    },
                )
            };
            let (path, bytes) = regular_file(dir, &picture.file).map_err(refused)?;
            let format = Format::of(&bytes)
                .ok_or_else(|| refused("is not a PNG, JPEG or WebP image".to_owned()))?;
            Ok(Taken {
                sha256: sha256::hex(&bytes),
                place: picture.place,
                state: picture.state,
                format,
                path,
            })
        })
        .collect()
}

/// The file at `relative` inside `dir`, and its bytes, when no part of the path is a symbolic link,
/// it is a regular file and it is no larger than [`MAX_PICTURE_BYTES`].
fn regular_file(dir: &Path, relative: &str) -> Result<(PathBuf, Vec<u8>), String> {
    let mut path = dir.to_path_buf();
    for component in Path::new(relative).components() {
        let Component::Normal(part) = component else {
            return Err("is not inside the evidence directory".to_owned());
        };
        path.push(part);
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| format!("cannot be read: {error}"))?;
        if metadata.file_type().is_symlink() {
            return Err("is reached through a symbolic link".to_owned());
        }
    }
    let metadata =
        fs::symlink_metadata(&path).map_err(|error| format!("cannot be read: {error}"))?;
    if !metadata.is_file() {
        return Err("is not a regular file".to_owned());
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .and_then(|file| file.take(MAX_PICTURE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| format!("cannot be read: {error}"))?;
    if bytes.len() as u64 > MAX_PICTURE_BYTES {
        return Err("is larger than 10 MiB".to_owned());
    }
    Ok((path, bytes))
}

fn tail(log: &mut fs::File) -> String {
    let mut written = Vec::new();
    let _ = log
        .seek(SeekFrom::Start(0))
        .and_then(|_| log.read_to_end(&mut written));
    output::tail(&written)
}

/// A place in a state that a step report shows by its pictures, at least one of which exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Differs {
    pub(crate) place: String,
    pub(crate) state: String,
    /// The base commit's picture, as a path inside the folder the shown pictures are copied to, or
    /// `None` when the step added this place and state.
    pub(crate) base: Option<String>,
    /// The step commit's picture, or `None` when the step removed it.
    pub(crate) step: Option<String>,
}

/// What a step report shows of a picture comparison.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct PictureComparison {
    /// The places and states whose pictures differ, in order.
    pub(crate) differ: Vec<Differs>,
    /// The places and states pictured the same at both commits, in order.
    pub(crate) same: Vec<(String, String)>,
}

impl PictureComparison {
    /// The copied images of the first `shown` places and states that differ, as paths inside the
    /// folder they were copied into, for the CLI to attach.
    pub(crate) fn files(&self, shown: usize) -> Vec<String> {
        self.differ
            .iter()
            .take(shown)
            .flat_map(|differs| [differs.base.clone(), differs.step.clone()])
            .flatten()
            .collect()
    }

    /// How many places and states changed, were added and were removed.
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        let count = |test: fn(&Differs) -> bool| self.differ.iter().filter(|d| test(d)).count();
        (
            count(|d| d.base.is_some() && d.step.is_some()),
            count(|d| d.base.is_none()),
            count(|d| d.step.is_none()),
        )
    }
}

/// The base commit's and the step commit's picture of one place and state.
type Pair<'a> = (Option<&'a Taken>, Option<&'a Taken>);

/// Compares the pictures of each place and state by their hashes, and copies the ones that differ
/// into `dir` under names of its own, `base/1.png` and `step/1.png`, for a step report to show.
pub(crate) fn compare(base: &[Taken], step: &[Taken], dir: &Path) -> io::Result<PictureComparison> {
    let mut pairs: BTreeMap<(&str, &str), Pair<'_>> = BTreeMap::new();
    for taken in base {
        pairs.entry((&taken.place, &taken.state)).or_default().0 = Some(taken);
    }
    for taken in step {
        pairs.entry((&taken.place, &taken.state)).or_default().1 = Some(taken);
    }
    let mut comparison = PictureComparison::default();
    for ((place, state), (before, after)) in pairs {
        if let (Some(before), Some(after)) = (before, after)
            && before.sha256 == after.sha256
        {
            comparison.same.push((place.to_owned(), state.to_owned()));
            continue;
        }
        let number = comparison.differ.len() + 1;
        let copy = |side: &str, taken: Option<&Taken>| -> io::Result<Option<String>> {
            let Some(taken) = taken else {
                return Ok(None);
            };
            let name = format!("{side}/{number}.{}", taken.format.extension());
            fs::create_dir_all(dir.join(side))?;
            fs::copy(&taken.path, dir.join(&name))?;
            Ok(Some(name))
        };
        let base = copy("base", before)?;
        let step = copy("step", after)?;
        comparison.differ.push(Differs {
            place: place.to_owned(),
            state: state.to_owned(),
            base,
            step,
        });
    }
    Ok(comparison)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfirst";

    fn manifest(dir: &Path, pictures: &[(&str, &str, &str)]) {
        let listed: Vec<String> = pictures
            .iter()
            .map(|(place, state, file)| {
                format!(r#"{{"place": "{place}", "state": "{state}", "file": "{file}"}}"#)
            })
            .collect();
        fs::write(
            dir.join(PictureManifest::FILE),
            format!(r#"{{"pictures": [{}]}}"#, listed.join(",")),
        )
        .unwrap();
    }

    fn refusal(dir: &Path) -> String {
        read(dir, Side::Step).unwrap_err().to_string()
    }

    #[test]
    fn a_listed_image_is_taken_with_its_hash() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("home.png"), PNG).unwrap();
        manifest(dir.path(), &[("home", "empty", "home.png")]);
        let taken = read(dir.path(), Side::Step).unwrap();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].format, Format::Png);
        assert_eq!(taken[0].sha256, sha256::hex(PNG));
    }

    #[test]
    fn a_file_that_is_not_a_picture_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let secret = elsewhere.path().join("secret");
        fs::write(&secret, "token = not a picture").unwrap();
        symlink(&secret, dir.path().join("linked.png")).unwrap();
        manifest(dir.path(), &[("home", "empty", "linked.png")]);
        assert!(refusal(dir.path()).ends_with("`linked.png` is reached through a symbolic link"));

        fs::write(dir.path().join("key.png"), "token = not a picture").unwrap();
        manifest(dir.path(), &[("home", "empty", "key.png")]);
        assert!(refusal(dir.path()).ends_with("`key.png` is not a PNG, JPEG or WebP image"));

        fs::create_dir(dir.path().join("shots")).unwrap();
        manifest(dir.path(), &[("home", "empty", "shots")]);
        assert!(refusal(dir.path()).ends_with("`shots` is not a regular file"));

        fs::remove_file(dir.path().join(PictureManifest::FILE)).unwrap();
        symlink(&secret, dir.path().join(PictureManifest::FILE)).unwrap();
        assert!(refusal(dir.path()).contains("is reached through a symbolic link"));
    }

    #[test]
    fn pictures_are_compared_by_their_hashes() {
        let base_dir = tempfile::tempdir().unwrap();
        let step_dir = tempfile::tempdir().unwrap();
        let shown = tempfile::tempdir().unwrap();
        for (dir, changed) in [
            (base_dir.path(), &b"\x89PNG\r\n\x1a\nold"[..]),
            (step_dir.path(), &b"\x89PNG\r\n\x1a\nnew"[..]),
        ] {
            fs::write(dir.join("same.png"), PNG).unwrap();
            fs::write(dir.join("changed.png"), changed).unwrap();
        }
        fs::write(base_dir.path().join("removed.png"), PNG).unwrap();
        fs::write(step_dir.path().join("added.png"), PNG).unwrap();
        manifest(
            base_dir.path(),
            &[
                ("home", "empty", "same.png"),
                ("settings", "default", "changed.png"),
                ("old", "default", "removed.png"),
            ],
        );
        manifest(
            step_dir.path(),
            &[
                ("home", "empty", "same.png"),
                ("settings", "default", "changed.png"),
                ("new", "default", "added.png"),
            ],
        );
        let base = read(base_dir.path(), Side::Base).unwrap();
        let step = read(step_dir.path(), Side::Step).unwrap();

        let comparison = compare(&base, &step, shown.path()).unwrap();
        assert_eq!(comparison.same, [("home".to_owned(), "empty".to_owned())]);
        let differ: Vec<(&str, Option<&str>, Option<&str>)> = comparison
            .differ
            .iter()
            .map(|d| (d.place.as_str(), d.base.as_deref(), d.step.as_deref()))
            .collect();
        assert_eq!(
            differ,
            [
                ("new", None, Some("step/1.png")),
                ("old", Some("base/2.png"), None),
                ("settings", Some("base/3.png"), Some("step/3.png")),
            ]
        );
        assert_eq!(
            comparison.files(3),
            ["step/1.png", "base/2.png", "base/3.png", "step/3.png"]
        );
        assert_eq!(comparison.files(2), ["step/1.png", "base/2.png"]);
        assert_eq!(
            fs::read(shown.path().join("step/3.png")).unwrap(),
            b"\x89PNG\r\n\x1a\nnew"
        );
    }
}
