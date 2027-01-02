//! Labs › Use your own speech model: GGUF files the person imports from
//! disk, beside the pinned catalog. An import is checked from its header
//! alone (architecture, variant, languages, and tensor types every build runs
//! on Metal and Vulkan, plus the K quants Labs › Smaller model files allows on
//! macOS) before transcribe.cpp ever loads it, then copied into
//! `models/custom/` under its SHA-256, with a receipt of its size and digest
//! and a manifest of what its metadata declared. Its ID (`custom-` and the
//! digest's first 16 hex digits) is stable across launches and machines.
//!
//! The digest identifies the file Hex copied; it is not a publisher's
//! checksum and Hex vouches for nothing in it. A saved choice of an import
//! that is missing, changed since it was imported, or behind its Labs toggle
//! stays saved, and the listener runs the default model until it is fixed
//! ([`runnable`]).

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use color_eyre::eyre::{Result, WrapErr, bail, eyre};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::gguf_header::{self, GgufHeader, TensorTypes};
use super::models::{
    GgufArtifact, ModelDefinition, ModelRef, ModelRuntime, TranscriptionModelId,
    TranscriptionSelection, is_known_language, known_language, models_dir,
};

const PREFIX: &str = "custom-";
const DIGITS: usize = 16;
const MAX_NAME_CHARS: usize = 64;

/// The model families Hex's runtime handles, with the names people know.
const ARCHITECTURES: [(&str, &str); 9] = [
    ("parakeet", "Parakeet"),
    ("omni_ears_fast", "Hex ASR"),
    ("whisper", "Whisper"),
    ("qwen3_asr", "Qwen3-ASR"),
    ("cohere_asr", "Cohere Transcribe"),
    ("cohere_v2", "Cohere Transcribe 2"),
    ("sensevoice", "SenseVoice"),
    ("gigaam", "GigaAM"),
    ("granite_speech5_ctc", "Granite Speech"),
    // Mistral's offline Voxtral 2507 (#4642). It reads no prompt and doesn't
    // report the language it heard, so it gets no vocabulary and Auto keeps
    // every language, as any family the shared matches don't name.
    ("voxtral", "Voxtral"),
];

/// The header key a Parakeet with a language prompt (`target_lang`) carries:
/// the locales its prompt dictionary resolves.
const PROMPT_LOCALES: &str = "stt.parakeet.prompt.dictionary.locales";

/// The header key a GigaAM conditioned on a language embedding (GigaAM
/// Multilingual) carries: the codes of its table's rows after `auto`. The
/// runtime looks up the selected language's row, so the hint must reach it.
const GIGAAM_LANGUAGE_CODES: &str = "stt.gigaam.language.codes";

/// Whether the header declares a language prompt the runtime reads: a
/// Parakeet's prompt dictionary or a GigaAM's language table.
fn declares_language_prompt(architecture: &str, header: &GgufHeader) -> bool {
    let key = match architecture {
        "parakeet" => PROMPT_LOCALES,
        "gigaam" => GIGAAM_LANGUAGE_CODES,
        _ => return false,
    };
    header
        .string_arrays
        .get(key)
        .is_some_and(|codes| !codes.is_empty())
}

/// Whether a family takes a language prompt: Parakeet, GigaAM, and Granite
/// Speech's CTC heads don't (their catalog entries are the same) unless the
/// file declares a language prompt ([`declares_language_prompt`]); the other
/// families do.
fn takes_language_hint(architecture: &str, language_prompt: bool) -> bool {
    language_prompt
        || !matches!(
            architecture,
            "parakeet" | "omni_ears_fast" | "gigaam" | "granite_speech5_ctc"
        )
}

/// Whether an import offers Auto: the header's lang_detect decides, except
/// that Granite Speech's CTC head transcribes whichever of its languages it
/// hears, so it offers Auto as its catalog entry does even though the pinned
/// file leaves lang_detect off, and a GigaAM with a language table has an
/// `auto` row the runtime conditions on when it gets no hint
/// ([`super::definitions::has_auto_slot`]).
fn detects_language(architecture: &str, declared: bool, language_prompt: bool) -> bool {
    declared
        || matches!(architecture, "granite_speech5_ctc" | "omni_ears_fast")
        || (language_prompt && super::definitions::has_auto_slot(architecture))
}

/// An imported model's stable ID: `custom-` and the first 16 hex digits of
/// the file's SHA-256.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct CustomModelId([u8; PREFIX.len() + DIGITS]);

impl CustomModelId {
    fn from_sha256(sha256: &str) -> Self {
        Self::parse(&format!("{PREFIX}{}", &sha256[..DIGITS])).expect("a SHA-256 is hex")
    }

    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix(PREFIX)?;
        (digits.len() == DIGITS
            && digits
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| {
            let mut id = [0_u8; PREFIX.len() + DIGITS];
            id.copy_from_slice(text.as_bytes());
            Self(id)
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("a custom model ID is ASCII")
    }

    fn digits(&self) -> &str {
        &self.as_str()[PREFIX.len()..]
    }
}

impl std::fmt::Debug for CustomModelId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// What the import's metadata declared, saved beside the file.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Manifest {
    /// The name the picker shows; starts as `metadata_name`, editable.
    name: String,
    metadata_name: String,
    architecture: String,
    variant: String,
    languages: Vec<String>,
    detects_language: bool,
    bytes: u64,
    sha256: String,
    /// The imported file's name, for provenance; the original stays where it was.
    source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<String>,
    imported_at: u64,
    /// A file found on this computer and used where it is (the Hugging Face
    /// cache), never copied, written, or deleted; `None` for Hex's own copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    /// Where a found file came from: `owner/name@abcdef1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    /// Its weights include K-quant tensors, which run only while Labs ›
    /// Smaller model files is on. Older manifests were all imports Hex
    /// could run, so they read as false.
    #[serde(default)]
    k_quants: bool,
    /// Its header declares a language prompt (a Parakeet with
    /// `target_lang`, or a GigaAM with a language table), so the selected
    /// language reaches the model. Older manifests read as false until the
    /// file is imported again.
    #[serde(default)]
    language_prompt: bool,
}

/// The receipt every model file has: the size and digest Hex checked, and
/// the modification time that proves the file is still that one.
#[derive(Deserialize, Serialize)]
pub(crate) struct Receipt {
    bytes: u64,
    pub(crate) sha256: String,
    modified_ns: u64,
    /// The file's inode (`found_models::inode`), where the OS reports one.
    /// Older receipts saved a `file_id` that mixed in the volume's device
    /// number, which macOS can renumber at a restart; it is ignored, so
    /// those receipts hold on size and modification time alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inode: Option<u64>,
}

impl Receipt {
    pub(crate) fn of(file: &Path, sha256: String) -> Result<Self> {
        let metadata = fs::metadata(file)?;
        Ok(Self {
            bytes: metadata.len(),
            sha256,
            modified_ns: super::models::modified_ns(&metadata)
                .ok_or_else(|| eyre!("the file's modification time is unavailable"))?,
            inode: super::found_models::inode(&metadata),
        })
    }

    /// Whether `metadata` is still the file this receipt describes.
    pub(crate) fn holds(&self, metadata: &fs::Metadata) -> bool {
        self.bytes == metadata.len()
            && super::models::modified_ns(metadata) == Some(self.modified_ns)
            && (self.inode.is_none() || self.inode == super::found_models::inode(metadata))
    }
}

/// Whether an imported model can run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Ready,
    /// Its file or manifest is gone.
    Missing,
    /// Its file is not the one imported (size or modification time).
    Changed,
}

/// One imported model, as the picker, `hex model list`, and the local API
/// show it.
#[derive(Clone)]
pub struct Imported {
    pub definition: ModelRef,
    pub architecture: &'static str,
    pub sha256: String,
    pub source: String,
    pub license: Option<String>,
    /// A found file used where it is: `owner/name@abcdef1`.
    pub origin: Option<String>,
    /// Used where it is (a found file, or one added in place), never
    /// copied: removing it only forgets it.
    pub in_place: bool,
}

struct Entry {
    id: CustomModelId,
    manifest: Manifest,
    /// One live definition per import. A rename, an in-place change, or a
    /// re-import replaces it; the old one drops with its last reader.
    definition: Arc<ModelDefinition>,
    receipt: Option<Receipt>,
}

#[derive(Default)]
struct Registry {
    /// The folder and modification time the entries were read at.
    stamp: Option<(PathBuf, Option<SystemTime>)>,
    entries: Vec<Entry>,
    /// The last id that had no import, so a saved selection from another
    /// machine does not allocate a placeholder every frame.
    placeholder: Option<(CustomModelId, Arc<ModelDefinition>)>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);

fn registry() -> MutexGuard<'static, Registry> {
    let mut registry = REGISTRY.lock().unwrap_or_else(|error| error.into_inner());
    registry.refresh();
    registry
}

fn invalidate() {
    REGISTRY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .stamp = None;
}

pub fn directory() -> Result<PathBuf> {
    Ok(models_dir()?.join("custom"))
}

impl Registry {
    fn refresh(&mut self) {
        let Ok(directory) = directory() else {
            self.entries.clear();
            return;
        };
        let modified = fs::metadata(&directory)
            .and_then(|metadata| metadata.modified())
            .ok();
        if self.stamp.as_ref() == Some(&(directory.clone(), modified)) {
            return;
        }
        let mut entries = Vec::new();
        if let Ok(files) = fs::read_dir(&directory) {
            for file in files.flatten() {
                let path = file.path();
                let Some(id) = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .filter(|_| {
                        path.extension()
                            .is_some_and(|extension| extension == "json")
                    })
                    .and_then(|stem| CustomModelId::parse(&format!("{PREFIX}{stem}")))
                else {
                    continue;
                };
                let manifest = fs::read(&path)
                    .ok()
                    .and_then(|data| serde_json::from_slice::<Manifest>(&data).ok());
                let Some(manifest) = manifest else {
                    tracing::warn!(path = %path.display(), "ignoring an unreadable imported model manifest");
                    continue;
                };
                let definition = match self
                    .entries
                    .iter()
                    .find(|entry| entry.id == id && entry.manifest == manifest)
                {
                    Some(entry) => Arc::clone(&entry.definition),
                    None => Arc::new(build(id, &manifest)),
                };
                let receipt = fs::read(receipt_path(&model_file(&directory, id)))
                    .ok()
                    .and_then(|data| serde_json::from_slice::<Receipt>(&data).ok())
                    .filter(|receipt| receipt.sha256 == manifest.sha256);
                entries.push(Entry {
                    id,
                    manifest,
                    definition,
                    receipt,
                });
            }
        }
        entries.sort_by(|left, right| {
            left.manifest
                .name
                .to_lowercase()
                .cmp(&right.manifest.name.to_lowercase())
                .then(left.id.as_str().cmp(right.id.as_str()))
        });
        self.entries = entries;
        self.stamp = Some((directory, modified));
    }

    fn entry(&self, id: CustomModelId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }
}

fn model_file(directory: &Path, id: CustomModelId) -> PathBuf {
    directory.join(format!("{}.gguf", id.digits()))
}

/// Where an import's file is: Hex's copy, or the found file it uses in place.
fn located(directory: &Path, id: CustomModelId, manifest: &Manifest) -> PathBuf {
    manifest
        .path
        .clone()
        .unwrap_or_else(|| model_file(directory, id))
}

fn manifest_file(directory: &Path, id: CustomModelId) -> PathBuf {
    directory.join(format!("{}.json", id.digits()))
}

fn receipt_path(model: &Path) -> PathBuf {
    model.with_extension("gguf.verified.json")
}

/// An owned definition for `manifest`, as the catalog's are. The registry
/// keeps one per import and replaces it on a rename or an in-place change, so
/// the strings it owns drop with the last reader that held the old one.
fn build(id: CustomModelId, manifest: &Manifest) -> ModelDefinition {
    let languages: Vec<&'static str> = manifest
        .languages
        .iter()
        .filter_map(|code| known_language(code))
        .collect();
    let languages: Cow<'static, [&'static str]> = if languages.is_empty() {
        Cow::Borrowed(&["en"])
    } else {
        Cow::Owned(languages)
    };
    // Every import is checked against ARCHITECTURES when it is added, so a
    // manifest edited by hand is the only way here; it reads as "unknown"
    // rather than leaking the string it declared.
    let architecture = ARCHITECTURES
        .iter()
        .find(|(name, _)| *name == manifest.architecture)
        .map_or("unknown", |(name, _)| *name);
    let artifact = GgufArtifact {
        // `models_dir().join` keeps an absolute path, so a found file loads
        // where it is.
        filename: Cow::Owned(manifest.path.as_ref().map_or_else(
            || format!("custom/{}.gguf", id.digits()),
            |path| path.to_string_lossy().into_owned(),
        )),
        stored_as: None,
        revision: "",
        repository: "",
        bytes: manifest.bytes,
        sha256: Cow::Owned(manifest.sha256.clone()),
        architecture,
        variant: Cow::Owned(manifest.variant.clone()),
    };
    ModelDefinition {
        id: TranscriptionModelId::Custom(id),
        name: Cow::Owned(manifest.name.clone()),
        realtime: "Unknown",
        word_error_rate: None,
        streams: false,
        runtime: ModelRuntime::Gguf(Cow::Owned(artifact)),
        languages,
        accepts_language_hint: takes_language_hint(architecture, manifest.language_prompt),
        // The header's lang_detect decides Auto (Granite, and a GigaAM with a
        // language table, always offer it). A no-hint family (Parakeet,
        // GigaAM) hears the language itself without a hint, the way the
        // catalog's v3-type entries do.
        supports_language_detection: detects_language(
            architecture,
            manifest.detects_language,
            manifest.language_prompt,
        ),
    }
}

/// The definition for `id`: its manifest's, or a placeholder that is never
/// available when nothing is imported under it (a deleted import, or an ID
/// from another machine's settings).
pub fn definition(id: CustomModelId) -> ModelRef {
    let mut registry = registry();
    if let Some(entry) = registry.entry(id) {
        return ModelRef::Custom(Arc::clone(&entry.definition));
    }
    if let Some((cached, definition)) = &registry.placeholder
        && *cached == id
    {
        return ModelRef::Custom(Arc::clone(definition));
    }
    let definition = Arc::new(build(id, &placeholder_manifest()));
    registry.placeholder = Some((id, Arc::clone(&definition)));
    ModelRef::Custom(definition)
}

fn placeholder_manifest() -> Manifest {
    Manifest {
        name: "Imported model".into(),
        metadata_name: String::new(),
        architecture: String::new(),
        variant: String::new(),
        languages: vec!["en".into()],
        detects_language: false,
        bytes: 0,
        sha256: "0".repeat(64),
        source: String::new(),
        license: None,
        repository: None,
        imported_at: 0,
        path: None,
        origin: None,
        k_quants: false,
        language_prompt: false,
    }
}

/// Whether a found file is already in use as an import.
pub fn uses_path(path: &Path) -> bool {
    registry()
        .entries
        .iter()
        .any(|entry| entry.manifest.path.as_deref() == Some(path))
}

/// Whether `id` names an import, available or not.
pub fn is_registered(id: CustomModelId) -> bool {
    registry().entry(id).is_some()
}

pub fn status(id: CustomModelId) -> Status {
    let registry = registry();
    let Some(entry) = registry.entry(id) else {
        return Status::Missing;
    };
    let Ok(directory) = directory() else {
        return Status::Missing;
    };
    let Ok(metadata) = fs::metadata(located(&directory, id, &entry.manifest)) else {
        return Status::Missing;
    };
    match &entry.receipt {
        Some(receipt) if receipt.holds(&metadata) && receipt.bytes == entry.manifest.bytes => {
            Status::Ready
        }
        _ => Status::Changed,
    }
}

/// Whether `id` can be selected and run now.
pub fn usable(id: CustomModelId) -> bool {
    status(id) == Status::Ready
}

/// Every import and found file in use, ready or not, by name.
pub fn imported() -> Vec<Imported> {
    registry()
        .entries
        .iter()
        .map(|entry| Imported {
            definition: ModelRef::Custom(Arc::clone(&entry.definition)),
            architecture: match &entry.definition.runtime {
                ModelRuntime::Gguf(artifact) => artifact.architecture,
                ModelRuntime::AppleSpeech => "",
            },
            sha256: entry.manifest.sha256.clone(),
            source: entry.manifest.source.clone(),
            license: entry.manifest.license.clone(),
            origin: entry.manifest.origin.clone(),
            in_place: entry.manifest.path.is_some(),
        })
        .collect()
}

/// Whether `id`'s weights include K-quant tensors, which run only while
/// Labs › Smaller model files is on (macOS).
pub fn uses_k_quants(id: CustomModelId) -> bool {
    registry()
        .entry(id)
        .is_some_and(|entry| entry.manifest.k_quants)
}

/// Why the listener runs [`fallback`] in place of a saved selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FallbackReason {
    /// The import's file or manifest is gone.
    Missing,
    /// The import's file is not the one imported.
    Changed,
    /// Parakeet Ultra, or an import with K-quant weights, with its Labs
    /// toggle off.
    LabsOff,
}

/// Why `selection` can't run now, if it can't.
pub fn fallback_reason(selection: &TranscriptionSelection) -> Option<FallbackReason> {
    fallback_reason_where(selection, crate::labs::k_quant_models())
}

/// [`fallback_reason`] against `k_quants` rather than this process's Labs
/// switch, so a test can run either side of it.
fn fallback_reason_where(
    selection: &TranscriptionSelection,
    k_quants: bool,
) -> Option<FallbackReason> {
    match selection.model {
        TranscriptionModelId::Custom(id) => match status(id) {
            Status::Ready if !k_quants && uses_k_quants(id) => Some(FallbackReason::LabsOff),
            Status::Ready => None,
            Status::Missing => Some(FallbackReason::Missing),
            Status::Changed => Some(FallbackReason::Changed),
        },
        TranscriptionModelId::ParakeetUltra => {
            (!crate::labs::parakeet_ultra()).then_some(FallbackReason::LabsOff)
        }
        _ => None,
    }
}

/// The selection the listener runs for `selection`: the same one, unless it
/// can't run ([`fallback_reason`]), when it is a downloaded fallback. The
/// saved choice stays as it is until the person fixes it or picks another.
pub fn runnable(selection: &TranscriptionSelection) -> TranscriptionSelection {
    if fallback_reason(selection).is_some() {
        fallback()
    } else {
        selection.clone()
    }
}

/// The model the listener runs in place of an import that can't: the one
/// recommended for the system language when it is downloaded, else the
/// first downloaded catalog model, so the fallback never waits on a
/// download. With nothing downloaded it is the recommendation, which setup
/// then offers to download.
pub fn fallback() -> TranscriptionSelection {
    let language = crate::desktop::i18n::preferred_language();
    let recommended = super::models::recommended_selection(&language);
    let installed = |selection: &TranscriptionSelection| {
        let model = super::models::definition(selection.model);
        model.available() && super::models::is_installed(&model, &selection.language)
    };
    if installed(&recommended) {
        return recommended;
    }
    super::models::MODELS
        .iter()
        .map(|model| TranscriptionSelection {
            model: model.id,
            language: model.language_for(&recommended.language).to_owned(),
        })
        .find(installed)
        .unwrap_or(recommended)
}

/// The family name people know for `architecture`.
pub fn family(architecture: &str) -> &str {
    ARCHITECTURES
        .iter()
        .find(|(name, _)| *name == architecture)
        .map_or(architecture, |(_, family)| family)
}

/// What an import declares, once its header passes every check.
#[derive(Debug, PartialEq)]
pub(crate) struct Profile {
    pub(crate) name: String,
    pub(crate) architecture: String,
    pub(crate) variant: String,
    pub(crate) languages: Vec<String>,
    pub(crate) detects_language: bool,
    pub(crate) license: Option<String>,
    pub(crate) repository: Option<String>,
    /// Its weights include K-quant tensors, so it runs only while Labs ›
    /// Smaller model files is on.
    pub(crate) k_quants: bool,
    /// A Parakeet or GigaAM whose header declares a language prompt.
    pub(crate) language_prompt: bool,
}

/// The tensor types this process can run: Labs › Smaller model files adds
/// the K quants on macOS, where Metal's kernels cover them, and on Linux and
/// Windows while Speech engine is CPU.
pub(crate) fn tensor_types() -> TensorTypes {
    if crate::labs::k_quant_models() {
        TensorTypes::WITH_K_QUANTS
    } else {
        TensorTypes::STANDARD
    }
}

/// What else makes a refused K-quant import run: its lab, and on Linux and
/// Windows the speech engine on the CPU (only that, once the lab is on).
/// Nothing when the refusal isn't about K quants (`not_k_quants`).
fn k_quant_hint(not_k_quants: bool, macos: bool, needs_cpu: bool) -> &'static str {
    if not_k_quants {
        ""
    } else if macos {
        ", or turn on Labs › Smaller model files"
    } else if needs_cpu {
        ", or set the speech engine to CPU: hex settings set transcription_device cpu"
    } else {
        ", or turn on Labs › Smaller model files and set the speech engine to CPU"
    }
}

/// Checks a header against what Hex can run, with the reason when it can't.
/// What a header declares, or why Hex can't run it (also the hub-cache scan).
pub(crate) fn profile_of(
    header: &GgufHeader,
    file_name: &str,
    types: TensorTypes,
) -> Result<Profile> {
    profile(header, file_name, types)
}

fn profile(header: &GgufHeader, file_name: &str, types: TensorTypes) -> Result<Profile> {
    let Some(architecture) = header.string("general.architecture") else {
        bail!("it has no general.architecture, so Hex can't tell which model family it is");
    };
    if !ARCHITECTURES.iter().any(|(name, _)| *name == architecture) {
        bail!(
            "its architecture is {architecture}, so it was made for another program. Hex runs \
             only GGUF files converted with transcribe.cpp (Parakeet, Whisper, Qwen3-ASR, \
             Cohere Transcribe, SenseVoice, GigaAM, Granite Speech, or Voxtral); for a \
             model in Hex's list, download it from the list instead"
        );
    }
    let Some(variant) = header.string("stt.variant") else {
        bail!(
            "it has no stt.variant; convert it with transcribe.cpp's converter for {}",
            family(architecture)
        );
    };
    if header.tensor_types.is_empty() {
        bail!("it has no tensors");
    }
    let unsupported = header.unsupported_tensor_types(types);
    if !unsupported.is_empty() {
        let k_quant_lab = k_quant_hint(
            types.k_quants || !header.uses_k_quants(),
            cfg!(target_os = "macos"),
            crate::labs::k_quants_need_cpu(),
        );
        bail!(
            "it has {} tensors; Hex runs only {} weights {}. \
             Quantize it to Q8_0 with transcribe-quantize{k_quant_lab}",
            unsupported.join(", "),
            types.names(),
            types.platform()
        );
    }
    let mut languages: Vec<String> = Vec::new();
    for language in header
        .string_arrays
        .get("general.languages")
        .into_iter()
        .flatten()
    {
        let language = language.trim().to_lowercase();
        if is_known_language(&language) && !languages.contains(&language) {
            languages.push(language);
        }
    }
    if languages.is_empty() {
        bail!("its general.languages names no language Hex knows");
    }
    Ok(Profile {
        name: header
            .string("general.name")
            .map_or_else(|| file_name.to_owned(), clamp_name),
        architecture: architecture.to_owned(),
        variant: variant.to_owned(),
        languages,
        detects_language: header.bool("stt.capability.lang_detect"),
        license: header.string("general.license").map(str::to_owned),
        repository: header.string("general.repo_url").map(str::to_owned),
        k_quants: header.uses_k_quants(),
        language_prompt: declares_language_prompt(architecture, header),
    })
}

fn clamp_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_NAME_CHARS)
        .collect()
}

/// Checks `path` without copying it: what an import would say, or why it
/// would refuse. `types` is what the caller can run ([`tensor_types`]).
pub fn check(path: &Path, types: TensorTypes) -> Result<String> {
    let header = gguf_header::read(path)
        .map_err(|error| eyre!("{} can't be imported: {error}", display_name(path)))?;
    let profile = profile(&header, &file_stem(path), types)
        .map_err(|error| eyre!("{} can't be imported: {error}", display_name(path)))?;
    Ok(format!(
        "{} ({}, {}, {} languages)",
        profile.name,
        family(&profile.architecture),
        profile.variant,
        profile.languages.len()
    ))
}

fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map_or_else(
        || "Imported model".into(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

/// Imports the GGUF at `source`: checks its header, copies it into
/// `models/custom/` while hashing it, checks the copy again, and records it.
/// The original is never changed or removed. Importing the same file again
/// keeps the first import (renamed to `name` when given). On failure or
/// cancellation only this import's partial copy is removed.
pub fn import(source: &Path, name: Option<&str>, canceled: &AtomicBool) -> Result<CustomModelId> {
    import_with_types(source, name, canceled, tensor_types())
}

/// [`import`] against `types` rather than this process's switches, so a
/// test can run either side of Labs › Smaller model files.
pub(crate) fn import_with_types(
    source: &Path,
    name: Option<&str>,
    canceled: &AtomicBool,
    types: TensorTypes,
) -> Result<CustomModelId> {
    check(source, types)?;
    let directory = directory()?;
    fs::create_dir_all(&directory)?;
    let partial = directory.join(format!(
        ".import-{}-{}.partial",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    let result = copy_and_record(source, &partial, &directory, name, canceled, types);
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    invalidate();
    result
}

fn copy_and_record(
    source: &Path,
    partial: &Path,
    directory: &Path,
    name: Option<&str>,
    canceled: &AtomicBool,
    types: TensorTypes,
) -> Result<CustomModelId> {
    let (bytes, sha256) = copy_hashing(source, partial, canceled)
        .wrap_err_with(|| format!("could not copy {}", display_name(source)))?;
    // The copy is what runs, so the copy is what is checked.
    let header = gguf_header::read(partial)?;
    let profile = profile(&header, &file_stem(source), types)
        .map_err(|error| eyre!("{} can't be imported: {error}", display_name(source)))?;
    let id = CustomModelId::from_sha256(&sha256);
    let file = model_file(directory, id);
    let manifest_path = manifest_file(directory, id);
    let existing = fs::read(&manifest_path)
        .ok()
        .and_then(|data| serde_json::from_slice::<Manifest>(&data).ok())
        .filter(|manifest| manifest.sha256 == sha256);
    // The same file again: an intact copy stays; a missing or changed one is
    // replaced by this copy, keeping the import's name. Either way what the
    // header declares is read again, so an import recorded by an older Hex
    // picks up languages and prompts it now understands.
    if let Some(existing) = existing.clone().filter(|_| intact(&file, &sha256)) {
        fs::remove_file(partial)?;
        write_manifest(
            directory,
            id,
            &Manifest {
                name: match name {
                    Some(name) => valid_name(name)?,
                    None => existing.name.clone(),
                },
                languages: profile.languages,
                detects_language: profile.detects_language,
                k_quants: profile.k_quants,
                language_prompt: profile.language_prompt,
                ..existing
            },
        )?;
        return Ok(id);
    }
    crate::durable::sync_file(partial)?;
    fs::rename(partial, &file)?;
    crate::durable::sync_directory(directory)?;
    super::models::write_json_atomically(
        &receipt_path(&file),
        &Receipt::of(&file, sha256.clone())?,
    )?;
    write_manifest(
        directory,
        id,
        &Manifest {
            name: match (name, &existing) {
                (Some(name), _) => valid_name(name)?,
                (None, Some(existing)) => existing.name.clone(),
                (None, None) => profile.name.clone(),
            },
            metadata_name: profile.name,
            architecture: profile.architecture,
            variant: profile.variant,
            languages: profile.languages,
            detects_language: profile.detects_language,
            bytes,
            sha256,
            source: display_name(source),
            license: profile.license,
            repository: profile.repository,
            imported_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs()),
            path: None,
            origin: None,
            k_quants: profile.k_quants,
            language_prompt: profile.language_prompt,
        },
    )?;
    tracing::info!(id = id.as_str(), bytes, "imported a speech model");
    Ok(id)
}

/// Whether `file` is still the copy its receipt describes.
fn intact(file: &Path, sha256: &str) -> bool {
    let Ok(metadata) = fs::metadata(file) else {
        return false;
    };
    fs::read(receipt_path(file))
        .ok()
        .and_then(|data| serde_json::from_slice::<Receipt>(&data).ok())
        .is_some_and(|receipt| receipt.sha256 == sha256 && receipt.holds(&metadata))
}

fn copy_hashing(source: &Path, destination: &Path, canceled: &AtomicBool) -> Result<(u64, String)> {
    let mut input = File::open(source)?;
    let mut output = File::create(destination)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    let mut bytes = 0_u64;
    loop {
        if canceled.load(Ordering::Relaxed) {
            bail!("import canceled");
        }
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        bytes += read as u64;
    }
    output.flush()?;
    let sha256 = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((bytes, sha256))
}

fn write_manifest(directory: &Path, id: CustomModelId, manifest: &Manifest) -> Result<()> {
    super::models::write_json_atomically(&manifest_file(directory, id), manifest)?;
    invalidate();
    Ok(())
}

fn valid_name(name: &str) -> Result<String> {
    let name = clamp_name(name);
    if name.is_empty() {
        bail!("an imported model's name can't be empty");
    }
    Ok(name)
}

/// Checks Hex's copy of an import again: when its contents still match the
/// digest recorded at import (only its modification time moved, say), the
/// receipt is rewritten and the import is ready again. A copy that no
/// longer matches stays changed, and is never trusted on size alone.
pub fn repair(id: CustomModelId, canceled: &AtomicBool) -> Result<()> {
    let directory = directory()?;
    let manifest = fs::read(manifest_file(&directory, id))
        .ok()
        .and_then(|data| serde_json::from_slice::<Manifest>(&data).ok())
        .ok_or_else(|| eyre!("no imported model is {}", id.as_str()))?;
    let file = located(&directory, id, &manifest);
    if !file.is_file() {
        bail!(
            "{} is missing. Import it again, or remove it.",
            manifest.name
        );
    }
    if super::models::sha256_hex(&file, Some(canceled))? != manifest.sha256 {
        bail!(
            "{} no longer matches the file that was imported. Import it again, or remove it.",
            manifest.name
        );
    }
    super::models::write_json_atomically(
        &receipt_path(&model_file(&directory, id)),
        &Receipt::of(&file, manifest.sha256)?,
    )?;
    invalidate();
    Ok(())
}

/// Hex's verification for an import before it loads: its receipt still
/// holds, or a full rehash matches the digest recorded when it was chosen.
pub fn verify(id: CustomModelId, canceled: &AtomicBool) -> Result<PathBuf> {
    let directory = directory()?;
    let manifest = fs::read(manifest_file(&directory, id))
        .ok()
        .and_then(|data| serde_json::from_slice::<Manifest>(&data).ok())
        .ok_or_else(|| eyre!("no imported model is {}", id.as_str()))?;
    if status(id) != Status::Ready {
        repair(id, canceled)?;
    }
    Ok(located(&directory, id, &manifest))
}

/// Starts using a found file where it is: checks its header, hashes it in
/// full once (the digest must be the hub's blob name, when it has one), and
/// records it beside Hex's imports. Nothing is copied or written near the
/// file; forgetting it later removes only Hex's record.
pub fn adopt_in_place(
    path: &Path,
    blob_sha256: Option<&str>,
    origin: &str,
    canceled: &AtomicBool,
) -> Result<CustomModelId> {
    record_in_place(path, blob_sha256, Some(origin), canceled, tensor_types())
}

/// Labs › Use model files where they are: adds a file the person chose
/// and uses it where it is, as a found file is, so several accounts can
/// share one file. Its header is checked, it is hashed in full once, and
/// only Hex's receipt and record are written, in Hex's own folder. An
/// earlier import of the same file by copy keeps its name, and Hex's copy
/// goes once the OS shows the chosen file is a different one; choosing
/// Hex's copy itself changes nothing. Forgetting it later leaves the file.
pub fn add_in_place(path: &Path, canceled: &AtomicBool) -> Result<CustomModelId> {
    record_in_place(path, None, None, canceled, tensor_types())
}

fn record_in_place(
    path: &Path,
    blob_sha256: Option<&str>,
    origin: Option<&str>,
    canceled: &AtomicBool,
    types: TensorTypes,
) -> Result<CustomModelId> {
    let header = gguf_header::read(path)
        .map_err(|error| eyre!("{} can't be used: {error}", display_name(path)))?;
    let profile = profile(&header, &file_stem(path), types)
        .map_err(|error| eyre!("{} can't be used: {error}", display_name(path)))?;
    let sha256 = super::models::sha256_hex(path, Some(canceled))?;
    if blob_sha256.is_some_and(|blob| blob != sha256) {
        bail!(
            "{} doesn't match the checksum the Hugging Face cache recorded for it",
            display_name(path)
        );
    }
    let id = CustomModelId::from_sha256(&sha256);
    let directory = directory()?;
    fs::create_dir_all(&directory)?;
    let existing = fs::read(manifest_file(&directory, id))
        .ok()
        .and_then(|data| serde_json::from_slice::<Manifest>(&data).ok())
        .filter(|manifest| manifest.sha256 == sha256);
    let copy = model_file(&directory, id);
    // Hex's own copy reached through another spelling (a linked folder, a
    // case-insensitive name, a hard link) is already imported: using it "in
    // place" would delete the file it names.
    if existing
        .as_ref()
        .is_some_and(|existing| existing.path.is_none())
        && names_same_file(path, &copy)
    {
        tracing::info!(id = id.as_str(), path = %path.display(), "the file chosen to use in place is Hex's own copy; keeping the import as it is");
        return Ok(id);
    }
    super::models::write_json_atomically(
        &receipt_path(&model_file(&directory, id)),
        &Receipt::of(path, sha256.clone())?,
    )?;
    write_manifest(
        &directory,
        id,
        &Manifest {
            name: existing
                .as_ref()
                .map_or_else(|| profile.name.clone(), |existing| existing.name.clone()),
            metadata_name: profile.name,
            architecture: profile.architecture,
            variant: profile.variant,
            languages: profile.languages,
            detects_language: profile.detects_language,
            bytes: fs::metadata(path)?.len(),
            sha256,
            source: display_name(path),
            license: profile.license,
            repository: profile.repository,
            imported_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs()),
            path: Some(path.to_path_buf()),
            origin: origin.map(str::to_owned),
            k_quants: profile.k_quants,
            language_prompt: profile.language_prompt,
        },
    )?;
    // The same file imported by copy before: the file in place replaces
    // Hex's copy, but only once the OS shows they are two files. When it
    // can't tell, the copy stays.
    if existing.is_some_and(|existing| existing.path.is_none()) && independent(path, &copy) {
        match fs::remove_file(&copy) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%error, id = id.as_str(), "could not remove Hex's copy of a model now used in place");
            }
            _ => {}
        }
    }
    tracing::info!(id = id.as_str(), path = %path.display(), found = origin.is_some(), "using a speech model file where it is");
    Ok(id)
}

/// Whether two paths name the same file, after resolving links: the same
/// resolved path, or the same file to the OS (device and inode, or volume
/// and file index on Windows).
fn names_same_file(left: &Path, right: &Path) -> bool {
    matches!(
        (fs::canonicalize(left), fs::canonicalize(right)),
        (Ok(left), Ok(right)) if left == right
    ) || matches!(same_file::is_same_file(left, right), Ok(true))
}

/// Whether two paths are positively two different files: both resolve and
/// the OS reports different identities. Anything unreadable is not proof.
fn independent(left: &Path, right: &Path) -> bool {
    matches!(same_file::is_same_file(left, right), Ok(false))
}

/// Renames an import; only the picker's name changes.
pub fn rename(id: CustomModelId, name: &str) -> Result<()> {
    let directory = directory()?;
    let manifest = fs::read(manifest_file(&directory, id))
        .ok()
        .and_then(|data| serde_json::from_slice::<Manifest>(&data).ok())
        .ok_or_else(|| eyre!("no imported model is {}", id.as_str()))?;
    write_manifest(
        &directory,
        id,
        &Manifest {
            name: valid_name(name)?,
            ..manifest
        },
    )
}

/// Removes Hex's copy of an import, its receipt, and its manifest. The file
/// it was imported from is not touched.
pub fn remove(id: CustomModelId) -> Result<()> {
    let directory = directory()?;
    let in_place = fs::read(manifest_file(&directory, id))
        .ok()
        .and_then(|data| serde_json::from_slice::<Manifest>(&data).ok())
        .is_some_and(|manifest| manifest.path.is_some());
    if in_place {
        // A found file is only forgotten: its receipt and record go, the
        // file stays where it is.
        match fs::remove_file(receipt_path(&model_file(&directory, id))) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.into());
            }
            _ => {}
        }
    } else {
        super::models::remove_installed_at(&model_file(&directory, id))?;
    }
    match fs::remove_file(manifest_file(&directory, id)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    invalidate();
    tracing::info!(id = id.as_str(), "removed an imported speech model");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::gguf_header::tests::gguf;

    fn parakeet(name: &str) -> Vec<u8> {
        gguf(
            &[
                ("general.architecture", "parakeet"),
                ("general.name", name),
                ("stt.variant", "tdt-0.6b-primeline"),
                ("general.license", "cc-by-4.0"),
            ],
            &[("general.languages", &["en", "de", "xx"])],
            &[("stt.capability.lang_detect", true)],
            &[("encoder.weight", 8, 64), ("norm", 0, 16)],
        )
    }

    /// The same model quantized to Q6_K, which only Labs › Smaller model
    /// files runs.
    fn k_quant(name: &str) -> Vec<u8> {
        gguf(
            &[
                ("general.architecture", "parakeet"),
                ("general.name", name),
                ("stt.variant", "tdt-0.6b-primeline"),
            ],
            &[("general.languages", &["en"])],
            &[],
            &[("encoder.weight", 14, 512), ("norm", 0, 16)],
        )
    }

    fn temporary_models_dir() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "hex-custom-models-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).unwrap();
        super::super::models::set_test_models_dir(Some(directory.clone()));
        directory
    }

    #[test]
    fn an_import_is_copied_recorded_renamed_and_removed_leaving_the_original() {
        let models = temporary_models_dir();
        let source = models.join("primeline-Q8_0.gguf");
        fs::write(&source, parakeet("Parakeet primeLine")).unwrap();
        let id = import(&source, None, &AtomicBool::new(false)).unwrap();
        assert!(source.is_file(), "the original stays");
        let definition = definition(id);
        assert_eq!(definition.name, "Parakeet primeLine");
        assert_eq!(definition.id, TranscriptionModelId::Custom(id));
        assert_eq!(definition.languages.as_ref(), ["en", "de"].as_slice());
        assert!(!definition.accepts_language_hint && !definition.streams);
        assert!(is_registered(id));
        let ModelRuntime::Gguf(artifact) = &definition.runtime else {
            unreachable!("imports are GGUF files")
        };
        assert_eq!(artifact.bytes, fs::metadata(&source).unwrap().len());
        assert_eq!(
            artifact.sha256.as_ref(),
            super::super::models::sha256_hex(&source, None).unwrap()
        );
        assert!(
            super::super::models::model_path(&definition)
                .unwrap()
                .is_file()
        );
        // The same file again keeps the one import.
        assert_eq!(
            import(&source, Some("primeLine"), &AtomicBool::new(false)).unwrap(),
            id
        );
        assert_eq!(super::definition(id).name, "primeLine");
        // A copy whose time moved but whose contents match repairs; one
        // that changed stays refused.
        let copy = super::super::models::model_path(&super::definition(id)).unwrap();
        let receipt = receipt_path(&copy);
        let written = fs::read(&receipt).unwrap();
        fs::write(&receipt, br#"{"bytes":0,"sha256":"","modified_ns":0}"#).unwrap();
        invalidate();
        repair(id, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            serde_json::from_slice::<Receipt>(&fs::read(&receipt).unwrap())
                .unwrap()
                .sha256,
            serde_json::from_slice::<Receipt>(&written).unwrap().sha256
        );
        let mut bytes = fs::read(&copy).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&copy, bytes).unwrap();
        assert!(
            repair(id, &AtomicBool::new(false))
                .unwrap_err()
                .to_string()
                .contains("no longer matches")
        );
        fs::copy(&source, &copy).unwrap();
        repair(id, &AtomicBool::new(false)).unwrap();
        // Importing the file again restores a deleted copy under its name.
        fs::remove_file(&copy).unwrap();
        assert_eq!(import(&source, None, &AtomicBool::new(false)).unwrap(), id);
        assert!(copy.is_file());
        assert_eq!(super::definition(id).name, "primeLine");
        rename(id, "  German  Parakeet ").unwrap();
        assert_eq!(super::definition(id).name, "German Parakeet");
        assert!(rename(id, "  ").is_err());
        remove(id).unwrap();
        assert!(!is_registered(id));
        assert!(source.is_file());
        assert_eq!(super::definition(id).name, "Imported model");
        assert!(!super::definition(id).available());
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    /// The registry keeps one definition per import: renaming replaces it,
    /// and the old one is freed once nothing reads it.
    #[test]
    fn renaming_many_times_keeps_one_entry_and_frees_earlier_definitions() {
        let models = temporary_models_dir();
        let source = models.join("rename-Q8_0.gguf");
        fs::write(&source, parakeet("Renamed primeLine")).unwrap();
        let id = import(&source, None, &AtomicBool::new(false)).unwrap();
        // The loop keeps the last build strongly, so the check does not
        // depend on the shared registry still holding it when another test
        // thread refreshes it; every earlier build is kept as a weak handle
        // and must be freed.
        let mut earlier = Vec::new();
        let mut current = None;
        for index in 0..64 {
            rename(id, &format!("Name {index}")).unwrap();
            let build = match definition(id) {
                ModelRef::Custom(definition) => definition,
                ModelRef::Static(_) => unreachable!("an import gets a custom definition"),
            };
            if let Some(previous) = current.replace(build) {
                earlier.push(Arc::downgrade(&previous));
            }
        }
        let current = current.expect("a definition per rename");
        assert_eq!(registry().entries.len(), 1);
        assert_eq!(current.name, "Name 63");
        assert_eq!(earlier.len(), 63);
        assert!(
            earlier.iter().all(|weak| weak.upgrade().is_none()),
            "every earlier definition is freed once nothing reads it"
        );
        let weak = Arc::downgrade(&current);
        drop(current);
        remove(id).unwrap();
        let _ = definition(id);
        assert!(
            weak.upgrade().is_none(),
            "the removed import's definition is freed"
        );
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    /// A reader that took a snapshot keeps the name it read; the next read
    /// sees the rename.
    #[test]
    fn a_held_snapshot_keeps_its_name_across_a_rename() {
        let models = temporary_models_dir();
        let source = models.join("snapshot-Q8_0.gguf");
        fs::write(&source, parakeet("Snapshot primeLine")).unwrap();
        let id = import(&source, None, &AtomicBool::new(false)).unwrap();
        let held = definition(id);
        assert_eq!(held.name, "Snapshot primeLine");
        rename(id, "Renamed").unwrap();
        assert_eq!(definition(id).name, "Renamed");
        assert_eq!(held.name, "Snapshot primeLine");
        remove(id).unwrap();
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    /// Removing an import drops its definition once the last reader lets go;
    /// until then the snapshot stays valid, and the id reads as the
    /// placeholder.
    #[test]
    fn removing_an_import_frees_its_definition_after_the_last_reader() {
        let models = temporary_models_dir();
        let source = models.join("removed-Q8_0.gguf");
        fs::write(&source, parakeet("Removed primeLine")).unwrap();
        let id = import(&source, None, &AtomicBool::new(false)).unwrap();
        let held = definition(id);
        let weak = match &held {
            ModelRef::Custom(definition) => Arc::downgrade(definition),
            ModelRef::Static(_) => unreachable!("an import gets a custom definition"),
        };
        remove(id).unwrap();
        assert!(!is_registered(id));
        assert_eq!(held.name, "Removed primeLine");
        let placeholder = definition(id);
        assert_eq!(placeholder.name, "Imported model");
        assert!(!placeholder.available());
        drop(held);
        assert!(
            weak.upgrade().is_none(),
            "the removed import's definition is freed"
        );
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    /// An in-place change rebuilds the definition for the new file, and a
    /// snapshot taken before it keeps reading the old one.
    #[test]
    fn an_in_place_path_change_rebuilds_the_definition() {
        let models = temporary_models_dir();
        let first = models.join("in-place-first.gguf");
        fs::write(&first, parakeet("In place primeLine")).unwrap();
        let id = import(&first, Some("Mine"), &AtomicBool::new(false)).unwrap();
        let before = definition(id);
        let before_path = super::super::models::model_path(&before).unwrap();
        let second = models.join("second.gguf");
        fs::write(&second, parakeet("In place primeLine")).unwrap();
        assert_eq!(add_in_place(&second, &AtomicBool::new(false)).unwrap(), id);
        let after = definition(id);
        assert_eq!(super::super::models::model_path(&after).unwrap(), second);
        assert_eq!(
            super::super::models::model_path(&before).unwrap(),
            before_path
        );
        remove(id).unwrap();
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    #[test]
    fn a_file_added_in_place_is_recorded_by_path_copied_nowhere_and_forgetting_leaves_it() {
        let models = temporary_models_dir();
        let source = models.join("shared-primeline.gguf");
        fs::write(&source, parakeet("Shared primeLine")).unwrap();
        // An earlier import by copy keeps its name, and its copy goes.
        let id = import(&source, Some("Mine"), &AtomicBool::new(false)).unwrap();
        let copy = model_file(&directory().unwrap(), id);
        assert!(copy.is_file());
        assert_eq!(add_in_place(&source, &AtomicBool::new(false)).unwrap(), id);
        assert!(!copy.exists(), "nothing is copied");
        assert_eq!(status(id), Status::Ready);
        let model = definition(id);
        assert_eq!(model.name, "Mine");
        assert_eq!(super::super::models::model_path(&model).unwrap(), source);
        let added = imported()
            .into_iter()
            .find(|import| import.definition.id == TranscriptionModelId::Custom(id))
            .unwrap();
        assert!(added.in_place && added.origin.is_none());
        assert_eq!(added.source, "shared-primeline.gguf");
        remove(id).unwrap();
        assert!(!is_registered(id));
        assert!(source.is_file(), "forgetting leaves the file");
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    /// Hex's own copy chosen through a linked folder, a hard link, or
    /// (on a case-insensitive volume) another case is that copy: using it
    /// in place keeps the import as it is and never deletes the file.
    #[cfg(unix)]
    #[test]
    fn hex_s_own_copy_chosen_through_another_path_is_never_deleted() {
        let models = temporary_models_dir();
        let source = models.join("primeline.gguf");
        fs::write(&source, parakeet("Parakeet primeLine")).unwrap();
        let id = import(&source, Some("Mine"), &AtomicBool::new(false)).unwrap();
        let directory = directory().unwrap();
        let copy = model_file(&directory, id);
        let file_name = copy.file_name().unwrap();
        let linked = models.join("linked");
        std::os::unix::fs::symlink(&directory, &linked).unwrap();
        let hard = models.join("hard.gguf");
        fs::hard_link(&copy, &hard).unwrap();
        let mut chosen = vec![linked.join(file_name), hard];
        let other_case = models
            .join(
                directory
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_uppercase(),
            )
            .join(file_name);
        if other_case.is_file() {
            chosen.push(other_case);
        }
        for path in chosen {
            assert_eq!(add_in_place(&path, &AtomicBool::new(false)).unwrap(), id);
            assert!(copy.is_file(), "{} deleted Hex's copy", path.display());
            invalidate();
            assert_eq!(status(id), Status::Ready);
            let model = definition(id);
            assert_eq!(super::super::models::model_path(&model).unwrap(), copy);
            assert_eq!(model.name, "Mine");
        }
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    /// A separate file with the same bytes, here reached through a linked
    /// folder, is a different file: it replaces Hex's copy.
    #[cfg(unix)]
    #[test]
    fn an_independent_identical_file_replaces_hex_s_copy() {
        let models = temporary_models_dir();
        let bytes = parakeet("Parakeet primeLine");
        let original = models.join("primeline.gguf");
        fs::write(&original, &bytes).unwrap();
        let id = import(&original, None, &AtomicBool::new(false)).unwrap();
        let copy = model_file(&directory().unwrap(), id);
        let shared = models.join("shared");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join("primeline.gguf"), &bytes).unwrap();
        let linked = models.join("linked-shared");
        std::os::unix::fs::symlink(&shared, &linked).unwrap();
        let chosen = linked.join("primeline.gguf");
        assert_eq!(add_in_place(&chosen, &AtomicBool::new(false)).unwrap(), id);
        assert!(!copy.exists(), "the independent file replaces Hex's copy");
        assert!(original.is_file() && shared.join("primeline.gguf").is_file());
        invalidate();
        assert_eq!(status(id), Status::Ready);
        assert_eq!(
            super::super::models::model_path(&definition(id)).unwrap(),
            chosen
        );
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_relinked_copy_reads_as_changed_and_check_again_accepts_only_the_same_contents() {
        let models = temporary_models_dir();
        let shared = models.join("shared");
        fs::create_dir_all(&shared).unwrap();
        let source = shared.join("primeline.gguf");
        fs::write(&source, parakeet("Shared primeLine")).unwrap();
        let id = import(&source, None, &AtomicBool::new(false)).unwrap();
        assert_eq!(status(id), Status::Ready);
        let copy = model_file(&directory().unwrap(), id);
        // Hex's copy swapped for a link to the identical shared file.
        fs::remove_file(&copy).unwrap();
        std::os::unix::fs::symlink(&source, &copy).unwrap();
        invalidate();
        assert_eq!(status(id), Status::Changed);
        repair(id, &AtomicBool::new(false)).unwrap();
        assert_eq!(status(id), Status::Ready);
        // A link to other contents stays changed.
        let other = shared.join("other.gguf");
        fs::write(&other, parakeet("Another primeLine model")).unwrap();
        fs::remove_file(&copy).unwrap();
        std::os::unix::fs::symlink(&other, &copy).unwrap();
        invalidate();
        assert_eq!(status(id), Status::Changed);
        assert!(
            repair(id, &AtomicBool::new(false))
                .unwrap_err()
                .to_string()
                .contains("no longer matches")
        );
        assert_eq!(status(id), Status::Changed);
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    #[test]
    fn a_receipt_survives_a_renumbered_volume_but_not_another_file() {
        let models = temporary_models_dir();
        let file = models.join("model.gguf");
        fs::write(&file, b"weights").unwrap();
        let metadata = fs::metadata(&file).unwrap();
        let receipt = Receipt::of(&file, "ab".repeat(32)).unwrap();
        assert!(receipt.holds(&metadata));
        // An older receipt's `file_id` mixed in the volume's device number,
        // which macOS renumbers at a restart; size and time still prove it.
        let modified_ns = super::super::models::modified_ns(&metadata).unwrap();
        let legacy = format!(
            r#"{{"bytes":{},"sha256":"","modified_ns":{modified_ns},"file_id":12345}}"#,
            metadata.len()
        );
        assert!(
            serde_json::from_str::<Receipt>(&legacy)
                .unwrap()
                .holds(&metadata)
        );
        #[cfg(unix)]
        {
            let other = Receipt {
                inode: receipt.inode.map(|inode| inode ^ 1),
                ..receipt
            };
            assert!(!other.holds(&metadata));
        }
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    #[test]
    fn a_refused_or_canceled_import_leaves_nothing_behind() {
        let models = temporary_models_dir();
        let source = models.join("llama.gguf");
        fs::write(
            &source,
            gguf(
                &[("general.architecture", "llama")],
                &[],
                &[],
                &[("a", 0, 4)],
            ),
        )
        .unwrap();
        let error = import(&source, None, &AtomicBool::new(false)).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("llama.gguf can't be imported: its architecture is llama")
        );
        let good = models.join("good.gguf");
        fs::write(&good, parakeet("Good")).unwrap();
        assert!(import(&good, None, &AtomicBool::new(true)).is_err());
        let left: Vec<_> = fs::read_dir(directory().unwrap())
            .map(|files| files.flatten().map(|file| file.file_name()).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    #[test]
    fn a_saved_import_that_cannot_run_falls_back_and_stays_saved() {
        let id = CustomModelId::from_sha256(&"0f".repeat(32));
        let saved = TranscriptionSelection {
            model: TranscriptionModelId::Custom(id),
            language: "de".into(),
        };
        assert_ne!(status(id), Status::Ready);
        assert_eq!(runnable(&saved), fallback());
        let catalog = TranscriptionSelection::default();
        assert_eq!(runnable(&catalog), catalog);
    }

    #[test]
    fn ids_are_the_digest_prefix_and_parse_back() {
        let id = CustomModelId::from_sha256(&"ab12".repeat(16));
        assert_eq!(id.as_str(), "custom-ab12ab12ab12ab12");
        assert_eq!(CustomModelId::parse(id.as_str()), Some(id));
        for bad in [
            "custom-AB12AB12AB12AB12",
            "custom-ab12",
            "parakeet_v3",
            "custom-ab12ab12ab12ab1z",
        ] {
            assert_eq!(CustomModelId::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_parakeet_header_gives_its_profile() {
        let header = gguf_header::tests::read_header(parakeet("Parakeet primeLine"));
        let profile = profile(&header, "file", TensorTypes::STANDARD).unwrap();
        assert_eq!(profile.name, "Parakeet primeLine");
        assert_eq!(profile.architecture, "parakeet");
        assert_eq!(profile.languages, ["en", "de"]);
        assert!(profile.detects_language);
        assert_eq!(profile.license.as_deref(), Some("cc-by-4.0"));
        assert!(!profile.k_quants);
    }

    #[test]
    fn a_gigaam_header_is_accepted_and_takes_no_language_hint() {
        let header = gguf_header::tests::read_header(gguf(
            &[
                ("general.architecture", "gigaam"),
                ("general.name", "GigaAM v3"),
                ("stt.variant", "gigaam-v3-e2e-rnnt"),
            ],
            &[("general.languages", &["ru"])],
            &[("stt.capability.lang_detect", true)],
            &[("a", 8, 64)],
        ));
        let profile = profile(&header, "file", TensorTypes::STANDARD).unwrap();
        assert_eq!(profile.architecture, "gigaam");
        assert_eq!(family(&profile.architecture), "GigaAM");
        let cohere2_header = gguf_header::tests::read_header(gguf(
            &[
                ("general.architecture", "cohere_v2"),
                ("general.name", "Cohere Transcribe 2.0"),
                ("stt.variant", "cohere-transcribe-2.0"),
            ],
            &[("general.languages", &["en", "fr"])],
            &[("stt.capability.lang_detect", true)],
            &[("a", 0, 8), ("b", 8, 64)],
        ));
        let cohere2 = super::profile(&cohere2_header, "file", TensorTypes::STANDARD).unwrap();
        assert_eq!(cohere2.architecture, "cohere_v2");
        assert_eq!(family(&cohere2.architecture), "Cohere Transcribe 2");
        assert!(cohere2.detects_language);
        assert!(takes_language_hint(&cohere2.architecture, false));
        let manifest = Manifest {
            name: profile.name.clone(),
            metadata_name: profile.name,
            architecture: profile.architecture,
            variant: profile.variant,
            languages: profile.languages,
            detects_language: profile.detects_language,
            bytes: 1,
            sha256: "1a".repeat(32),
            source: "file".into(),
            license: None,
            repository: None,
            imported_at: 0,
            path: None,
            origin: None,
            k_quants: false,
            language_prompt: false,
        };
        let definition = build(CustomModelId::from_sha256(&manifest.sha256), &manifest);
        assert!(!definition.accepts_language_hint);
        assert!(
            definition.supports_language_detection,
            "a no-hint import whose header detects the language offers Auto"
        );
        assert!(takes_language_hint("whisper", false));
        assert!(!takes_language_hint("parakeet", false));
        assert!(takes_language_hint("parakeet", true));
        // A hint-taking family still needs the header's detection.
        let whisper = build(
            CustomModelId::from_sha256(&manifest.sha256),
            &Manifest {
                architecture: "whisper".into(),
                variant: "whisper-large-v3-turbo".into(),
                languages: vec!["en".into()],
                detects_language: false,
                ..manifest
            },
        );
        assert!(whisper.accepts_language_hint);
        assert!(!whisper.supports_language_detection);
    }

    #[test]
    fn every_catalog_family_can_be_imported_from_its_file() {
        // Someone whose in-app download fails can add the catalog's own file
        // instead (#3859), so no catalog family is refused as foreign.
        for model in super::super::models::MODELS {
            if let ModelRuntime::Gguf(artifact) = &model.runtime {
                let known = ARCHITECTURES
                    .iter()
                    .any(|(name, _)| *name == artifact.architecture);
                assert!(known, "{} can't be imported", artifact.architecture);
                // A Parakeet takes one only when its header declares a prompt.
                if artifact.architecture != "parakeet" {
                    assert_eq!(
                        takes_language_hint(artifact.architecture, false),
                        model.accepts_language_hint,
                        "{}: an import takes a hint as its catalog entry does",
                        model.name
                    );
                }
            }
        }
        let header = gguf_header::tests::read_header(gguf(
            &[
                ("general.architecture", "granite_speech5_ctc"),
                ("general.name", "Granite Speech 5.0"),
                ("stt.variant", "granite-speech-5.0-470m-turboctc"),
            ],
            &[("general.languages", &["en", "fr", "ja"])],
            &[],
            &[("a", 8, 64)],
        ));
        let granite = profile(&header, "file", TensorTypes::STANDARD).unwrap();
        assert_eq!(family(&granite.architecture), "Granite Speech");
        assert!(
            !granite.detects_language,
            "the pinned file leaves lang_detect off"
        );
        let manifest = Manifest {
            name: granite.name.clone(),
            metadata_name: granite.name,
            architecture: granite.architecture,
            variant: granite.variant,
            languages: granite.languages,
            detects_language: granite.detects_language,
            bytes: 1,
            sha256: "3c".repeat(32),
            source: "file".into(),
            license: None,
            repository: None,
            imported_at: 0,
            path: None,
            origin: None,
            k_quants: false,
            language_prompt: false,
        };
        let definition = build(CustomModelId::from_sha256(&manifest.sha256), &manifest);
        assert!(!definition.accepts_language_hint);
        assert!(
            definition.supports_language(super::super::models::AUTO_LANGUAGE),
            "an imported Granite offers Auto as its catalog entry does"
        );
    }

    #[test]
    fn a_voxtral_file_imports_with_its_languages_a_hint_and_auto_but_no_prompt() {
        // transcribe.cpp's Voxtral converter writes these keys (#4642).
        let header = gguf_header::tests::read_header(gguf(
            &[
                ("general.architecture", "voxtral"),
                ("general.name", "Voxtral Mini 3B"),
                ("stt.variant", "voxtral-mini-3b-2507"),
            ],
            &[("general.languages", &["en", "fr", "de", "nl", "hi"])],
            &[("stt.capability.lang_detect", true)],
            &[("a", 8, 64)],
        ));
        let voxtral = profile(&header, "file", TensorTypes::STANDARD).unwrap();
        assert_eq!(family(&voxtral.architecture), "Voxtral");
        assert_eq!(voxtral.languages, ["en", "fr", "de", "nl", "hi"]);
        let manifest = Manifest {
            name: voxtral.name.clone(),
            metadata_name: voxtral.name,
            architecture: voxtral.architecture,
            variant: voxtral.variant,
            languages: voxtral.languages,
            detects_language: voxtral.detects_language,
            bytes: 1,
            sha256: "5e".repeat(32),
            source: "file".into(),
            license: None,
            repository: None,
            imported_at: 0,
            path: None,
            origin: None,
            k_quants: false,
            language_prompt: false,
        };
        let definition = build(CustomModelId::from_sha256(&manifest.sha256), &manifest);
        assert_eq!(definition.architecture(), Some("voxtral"));
        assert!(definition.accepts_language_hint);
        assert!(definition.supports_language(super::super::models::AUTO_LANGUAGE));
        assert_eq!(
            definition.vocabulary_use(),
            super::super::models::VocabularyUse::None
        );
        assert!(!definition.reports_language());
    }

    #[test]
    fn a_parakeet_with_a_language_prompt_lists_bokmal_and_takes_the_selected_language() {
        let header = gguf_header::tests::read_header(gguf(
            &[
                ("general.architecture", "parakeet"),
                ("general.name", "Norwegian Parakeet"),
                ("stt.variant", "parakeet-tdt-0.6b-v3"),
                ("stt.parakeet.prompt.field", "target_lang"),
            ],
            &[
                ("general.languages", &["nb", "nn"]),
                (PROMPT_LOCALES, &["nb", "nn"]),
            ],
            &[],
            &[("a", 8, 64)],
        ));
        let profile = profile(&header, "file", TensorTypes::STANDARD).unwrap();
        assert_eq!(profile.languages, ["nb", "nn"]);
        assert!(profile.language_prompt);
        let manifest = Manifest {
            name: profile.name.clone(),
            metadata_name: profile.name,
            architecture: profile.architecture,
            variant: profile.variant,
            languages: profile.languages,
            detects_language: profile.detects_language,
            bytes: 1,
            sha256: "2b".repeat(32),
            source: "file".into(),
            license: None,
            repository: None,
            imported_at: 0,
            path: None,
            origin: None,
            k_quants: false,
            language_prompt: profile.language_prompt,
        };
        let definition = build(CustomModelId::from_sha256(&manifest.sha256), &manifest);
        assert_eq!(definition.language_choices(), ["nb", "nn"]);
        assert_eq!(
            super::super::models::language_name("nb"),
            "Norwegian Bokmål"
        );
        assert_eq!(definition.runtime_language_hint("nn"), Some("nn"));
        assert_eq!(definition.runtime_language_hint("nb"), Some("nb"));
        // A plain Parakeet still hears the language itself.
        let plain = build(
            CustomModelId::from_sha256(&manifest.sha256),
            &Manifest {
                language_prompt: false,
                ..manifest
            },
        );
        assert_eq!(plain.runtime_language_hint("nn"), None);
    }

    #[test]
    fn a_gigaam_with_a_language_table_takes_the_selected_language() {
        let gigaam = |arrays: &[(&str, &[&str])]| {
            let header = gguf_header::tests::read_header(gguf(
                &[
                    ("general.architecture", "gigaam"),
                    ("general.name", "GigaAM"),
                    ("stt.variant", "gigaam-multilingual-v2-e2e-rnnt"),
                ],
                arrays,
                &[],
                &[("a", 8, 64)],
            ));
            let profile = profile(&header, "file", TensorTypes::STANDARD).unwrap();
            let manifest = Manifest {
                name: profile.name.clone(),
                metadata_name: profile.name,
                architecture: profile.architecture,
                variant: profile.variant,
                languages: profile.languages,
                detects_language: profile.detects_language,
                bytes: 1,
                sha256: "4d".repeat(32),
                source: "file".into(),
                license: None,
                repository: None,
                imported_at: 0,
                path: None,
                origin: None,
                k_quants: false,
                language_prompt: profile.language_prompt,
            };
            build(CustomModelId::from_sha256(&manifest.sha256), &manifest)
        };
        let multilingual = gigaam(&[
            ("general.languages", &["ru", "en"]),
            (GIGAAM_LANGUAGE_CODES, &["ru", "en"]),
        ]);
        assert!(multilingual.accepts_language_hint);
        assert_eq!(multilingual.runtime_language_hint("ru"), Some("ru"));
        // Its table's `auto` row is what a run with no hint uses, so Auto is
        // offered though the file leaves lang_detect off (#4209).
        assert!(multilingual.supports_language_detection);
        assert_eq!(
            multilingual.language_choices()[0],
            super::super::models::AUTO_LANGUAGE
        );
        assert_eq!(
            multilingual.runtime_language_hint(super::super::models::AUTO_LANGUAGE),
            None
        );
        // A GigaAM without a language table (v3) still hears Russian itself.
        let russian_only = gigaam(&[("general.languages", &["ru"])]);
        assert!(!russian_only.accepts_language_hint);
        assert!(!russian_only.supports_language_detection);
        assert_eq!(russian_only.runtime_language_hint("ru"), None);
    }

    #[test]
    fn unsupported_files_are_refused_with_a_reason() {
        let reason = |bytes: Vec<u8>, types: TensorTypes| {
            profile(&gguf_header::tests::read_header(bytes), "file", types)
                .unwrap_err()
                .to_string()
        };
        assert!(
            reason(
                gguf(
                    &[("general.architecture", "llama")],
                    &[],
                    &[],
                    &[("a", 0, 4)]
                ),
                TensorTypes::STANDARD
            )
            .contains("its architecture is llama")
        );
        // A SenseVoice file made for another program names that, not a
        // family Hex says it runs (#1299).
        let other_runtime = reason(
            gguf(
                &[("general.architecture", "sensevoice-small")],
                &[],
                &[],
                &[("a", 0, 4)],
            ),
            TensorTypes::STANDARD,
        );
        assert!(other_runtime.contains("made for another program"));
        assert!(other_runtime.contains("converted with transcribe.cpp"));
        assert!(
            reason(gguf(&[], &[], &[], &[("a", 0, 4)]), TensorTypes::STANDARD)
                .contains("no general.architecture")
        );
        assert!(
            reason(
                gguf(
                    &[("general.architecture", "whisper")],
                    &[],
                    &[],
                    &[("a", 0, 4)]
                ),
                TensorTypes::STANDARD
            )
            .contains("no stt.variant")
        );
        let quantized = gguf(
            &[
                ("general.architecture", "whisper"),
                ("stt.variant", "whisper-small"),
            ],
            &[("general.languages", &["en"])],
            &[],
            &[("a", 12, 256)],
        );
        let refused = reason(quantized.clone(), TensorTypes::STANDARD);
        assert!(refused.contains("Q4_K (1) tensors"), "{refused}");
        assert!(
            refused.contains(&format!(
                "Hex runs only F32, F16, and Q8_0 weights {}",
                TensorTypes::STANDARD.platform()
            )),
            "{refused}"
        );
        // Labs › Smaller model files runs the K quants, so the same header
        // passes and its profile says why it needs the lab.
        let accepted = profile(
            &gguf_header::tests::read_header(quantized.clone()),
            "file",
            TensorTypes::WITH_K_QUANTS,
        )
        .unwrap();
        assert!(accepted.k_quants);
        // Neither list holds Q5_0, so it is refused either way.
        let legacy_quant = gguf(
            &[
                ("general.architecture", "whisper"),
                ("stt.variant", "whisper-small"),
            ],
            &[("general.languages", &["en"])],
            &[],
            &[("a", 6, 256)],
        );
        let refused = reason(legacy_quant, TensorTypes::WITH_K_QUANTS);
        assert!(refused.contains("Q5_0 (1) tensors"), "{refused}");
        assert!(
            refused.contains("Hex runs only F32, F16, Q8_0, Q4_K, Q5_K, and Q6_K"),
            "{refused}"
        );
        let no_languages = gguf(
            &[
                ("general.architecture", "whisper"),
                ("stt.variant", "whisper-small"),
            ],
            &[("general.languages", &["xx"])],
            &[],
            &[("a", 0, 4)],
        );
        let refused = reason(no_languages, TensorTypes::STANDARD);
        assert!(refused.contains("no language Hex knows"), "{refused}");
    }

    /// A K-quant file: refused everywhere until Labs › Smaller model files
    /// is on, recorded as needing the lab, and never run without it.
    #[test]
    fn a_k_quant_import_needs_the_lab_and_falls_back_without_it() {
        let models = temporary_models_dir();
        let source = models.join("primeline-Q6_K.gguf");
        fs::write(&source, k_quant("Parakeet Q6_K")).unwrap();
        // Off: refused, mentioning the type it found, and nothing is recorded.
        // The explicit types keep this off the process-wide switch.
        let error = import_with_types(
            &source,
            None,
            &AtomicBool::new(false),
            TensorTypes::STANDARD,
        )
        .unwrap_err();
        let reason = error.to_string();
        assert!(reason.contains("Q6_K (1) tensors"), "{reason}");
        assert!(reason.contains("Quantize it to Q8_0"), "{reason}");
        assert!(!is_registered(CustomModelId::from_sha256(
            &super::super::models::sha256_hex(&source, None).unwrap()
        )));
        // On: the copy is recorded and says why it needs the lab.
        let id = import_with_types(
            &source,
            None,
            &AtomicBool::new(false),
            TensorTypes::WITH_K_QUANTS,
        )
        .unwrap();
        assert_eq!(status(id), Status::Ready);
        assert!(uses_k_quants(id));
        // The picker and the tray leave it out while the lab is off, and the
        // selection gate names LabsOff, as for Parakeet Ultra: the saved
        // choice stays saved and the listener runs the fallback.
        let model = definition(id);
        assert!(!model.available_where(false, false));
        assert!(model.available_where(true, false));
        let saved = TranscriptionSelection {
            model: TranscriptionModelId::Custom(id),
            language: "en".into(),
        };
        assert_eq!(
            fallback_reason_where(&saved, false),
            Some(FallbackReason::LabsOff)
        );
        assert_eq!(fallback_reason_where(&saved, true), None);
        // A manifest written before the field existed still loads, and reads
        // as an import that needs no lab.
        let older: Manifest = serde_json::from_str(
            r#"{"name":"Old","metadata_name":"Old","architecture":"parakeet",
                "variant":"tdt-0.6b-primeline","languages":["en"],
                "detects_language":false,"bytes":1,"sha256":"00",
                "source":"old.gguf","imported_at":0}"#,
        )
        .unwrap();
        assert!(!older.k_quants, "an older manifest reads as no K quants");
        // A Q8_0 import needs no lab either way.
        let plain = models.join("primeline-Q8_0.gguf");
        fs::write(&plain, parakeet("Parakeet Q8_0")).unwrap();
        let plain_id =
            import_with_types(&plain, None, &AtomicBool::new(false), TensorTypes::STANDARD)
                .unwrap();
        assert!(!uses_k_quants(plain_id));
        assert!(definition(plain_id).available_where(false, false));
        assert!(definition(plain_id).available_where(true, false));
        remove(plain_id).unwrap();
        remove(id).unwrap();
        assert!(!is_registered(id));
        super::super::models::set_test_models_dir(None);
        fs::remove_dir_all(models).unwrap();
    }

    /// On Linux and Windows a refused K-quant import names only what is
    /// still missing: the lab and the CPU engine, or just the engine once
    /// the lab is on (#3590).
    #[test]
    fn a_k_quant_refusal_names_only_what_is_missing() {
        assert_eq!(k_quant_hint(true, false, true), "");
        assert_eq!(
            k_quant_hint(false, true, false),
            ", or turn on Labs › Smaller model files"
        );
        let both = k_quant_hint(false, false, false);
        assert!(
            both.contains("Labs › Smaller model files") && both.contains("CPU"),
            "{both}"
        );
        let engine = k_quant_hint(false, false, true);
        assert!(!engine.contains("Labs"), "{engine}");
        assert!(engine.contains("set the speech engine to CPU"), "{engine}");
    }
}
