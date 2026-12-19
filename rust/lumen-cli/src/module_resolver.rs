//! Module resolution for Lumen imports.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Compile a source file with import resolution.
pub fn compile_source_file(
    path: &Path,
    source: &str,
) -> Result<lumen_compiler::compiler::lir::LirModule, lumen_compiler::CompileError> {
    compile_source_file_located(path, source, false).map_err(|failure| failure.error)
}

/// A compile error paired with the exact input that produced it.
#[derive(Debug)]
pub struct SourceFailure {
    pub error: lumen_compiler::CompileError,
    pub source: String,
    pub filename: String,
}

impl SourceFailure {
    pub fn render(&self) -> String {
        lumen_compiler::format_error(&self.error, &self.source, &self.filename)
    }
}

/// Compile while preserving the source of errors in transitive imports.
pub fn compile_source_file_located(
    path: &Path,
    source: &str,
    allow_unstable: bool,
) -> Result<lumen_compiler::compiler::lir::LirModule, Box<SourceFailure>> {
    let (resolver, opts) = import_context(path, allow_unstable);
    let resolve_import = |module_path: &str| resolver.borrow_mut().resolve(module_path);
    lumen_compiler::compile_with_imports_and_origin(source, &resolve_import, &opts)
        .map_err(|failure| locate(*failure, path, source, &resolver))
}

/// A debug build of a source file and the files its cells came from.
pub struct DebugBuild {
    pub module: lumen_compiler::compiler::lir::LirModule,
    pub debug: lumen_compiler::compiler::debug_info::DebugInfo,
    /// Source file of each imported module, by logical import path.
    pub import_paths: HashMap<String, PathBuf>,
}

/// Compile a source file for the debugger.
pub fn compile_source_file_debug(
    path: &Path,
    source: &str,
    allow_unstable: bool,
) -> Result<DebugBuild, Box<SourceFailure>> {
    let (resolver, opts) = import_context(path, allow_unstable);
    let resolve_import = |module_path: &str| resolver.borrow_mut().resolve(module_path);
    let (module, debug) = lumen_compiler::compile_with_debug_info(source, &resolve_import, &opts)
        .map_err(|failure| locate(*failure, path, source, &resolver))?;
    let import_paths = resolver
        .into_inner()
        .cache
        .into_iter()
        .map(|(name, (path, _))| (name, path))
        .collect();
    Ok(DebugBuild {
        module,
        debug,
        import_paths,
    })
}

fn import_context(
    path: &Path,
    allow_unstable: bool,
) -> (RefCell<ModuleResolver>, lumen_compiler::CompileOptions) {
    let source_dir = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let mut resolver = ModuleResolver::new(source_dir.clone());

    if let Some(project_root) = find_project_root(&source_dir) {
        let src_dir = project_root.join("src");
        if src_dir.is_dir() && src_dir != source_dir {
            resolver.add_root(src_dir);
        }
        if project_root != source_dir {
            resolver.add_root(project_root);
        }
    }

    let entry_module = resolver.entry_module_name(path);
    let opts = lumen_compiler::CompileOptions {
        allow_unstable,
        entry_module,
        ..Default::default()
    };
    (RefCell::new(resolver), opts)
}

fn locate(
    (error, origin): (lumen_compiler::CompileError, Option<String>),
    path: &Path,
    source: &str,
    resolver: &RefCell<ModuleResolver>,
) -> Box<SourceFailure> {
    let (path, source) = origin
        .and_then(|key| resolver.borrow_mut().cache.remove(&key))
        .unwrap_or_else(|| (path.to_path_buf(), source.to_owned()));
    Box::new(SourceFailure {
        error,
        filename: path.display().to_string(),
        source,
    })
}

/// Find project root by looking for lumen.toml.
fn find_project_root(start: &Path) -> Option<PathBuf> {
    let mut dir = start.to_path_buf();
    loop {
        if dir.join("lumen.toml").exists() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Resolves import paths to source files.
///
/// Handles `.lm`, `.lumen`, `.lm.md`, and `.lumen.md` sources.
/// For module paths like "utils.math", checks:
/// - utils/math.lm
/// - utils/math.lumen
/// - utils/math.lm.md
/// - utils/math.lumen.md
pub struct ModuleResolver {
    /// Search roots for resolving relative imports.
    search_roots: Vec<PathBuf>,
    /// Cache of resolved module paths to source content
    cache: HashMap<String, (PathBuf, String)>,
}

impl ModuleResolver {
    /// Create a new module resolver rooted at `base_dir`.
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            search_roots: vec![base_dir],
            cache: HashMap::new(),
        }
    }

    /// Add an additional search root if not already present.
    pub fn add_root(&mut self, root: PathBuf) {
        if !self.search_roots.contains(&root) {
            self.search_roots.push(root);
        }
    }

    /// Derive the logical dotted module name for an entry source file relative to
    /// the best matching search root.
    ///
    /// Strips `.lm.md`, `.lumen.md`, `.lm`, and `.lumen` extensions, collapses
    /// trailing `/mod` or `/main` segments to the parent directory name, and falls
    /// back to the stripped filename stem when no search root matches `path`.
    pub fn entry_module_name(&self, path: &Path) -> Option<String> {
        let mut candidates: Vec<(usize, String, bool)> = Vec::new();
        let norm_path = normalize_cur_dir(path);

        for root in &self.search_roots {
            let norm_root = normalize_cur_dir(root);
            if norm_path.is_absolute() != norm_root.is_absolute() {
                continue;
            }
            let Ok(rel) = norm_path.strip_prefix(&norm_root) else {
                continue;
            };
            if let Some((name, is_bare_mod)) = module_name_from_rel_path(rel) {
                let rel_len = rel.components().count();
                candidates.push((rel_len, name, is_bare_mod));
            }
        }

        if candidates.is_empty() {
            if let Ok(canon_path) = std::fs::canonicalize(path) {
                for root in &self.search_roots {
                    let Ok(canon_root) = std::fs::canonicalize(root) else {
                        continue;
                    };
                    let Ok(rel) = canon_path.strip_prefix(&canon_root) else {
                        continue;
                    };
                    if let Some((name, is_bare_mod)) = module_name_from_rel_path(rel) {
                        let rel_len = rel.components().count();
                        candidates.push((rel_len, name, is_bare_mod));
                    }
                }
            }
        }

        if let Some((_, name, _)) = candidates
            .iter()
            .filter(|(_, _, is_bare_mod)| !*is_bare_mod)
            .min_by_key(|(rel_len, _, _)| *rel_len)
        {
            return Some(name.clone());
        }

        if let Some((_, name, _)) = candidates.iter().min_by_key(|(rel_len, _, _)| *rel_len) {
            return Some(name.clone());
        }

        let file_name = path.file_name()?.to_str()?;
        let stem = strip_lumen_extension(file_name);
        if stem.is_empty() {
            None
        } else {
            Some(stem.to_string())
        }
    }

    /// Resolve a module path to its source content.
    ///
    /// Module path format: "utils.math" resolves to a supported Lumen source path.
    pub fn resolve(&mut self, module_path: &str) -> Option<String> {
        // Check cache first
        if let Some((_, cached)) = self.cache.get(module_path) {
            return Some(cached.clone());
        }

        // Convert module.path.notation to filesystem path
        let fs_path = module_path.replace('.', "/");

        for root in &self.search_roots {
            let candidates = [
                root.join(format!("{}.lm", fs_path)),
                root.join(format!("{}.lumen", fs_path)),
                root.join(format!("{}.lm.md", fs_path)),
                root.join(format!("{}.lumen.md", fs_path)),
                root.join(fs_path.clone()).join("mod.lm"),
                root.join(fs_path.clone()).join("mod.lumen"),
                root.join(fs_path.clone()).join("mod.lm.md"),
                root.join(fs_path.clone()).join("mod.lumen.md"),
                root.join(fs_path.clone()).join("main.lm"),
                root.join(fs_path.clone()).join("main.lumen"),
                root.join(fs_path.clone()).join("main.lm.md"),
                root.join(fs_path.clone()).join("main.lumen.md"),
            ];

            for path in &candidates {
                if path.exists() {
                    if let Ok(source) = std::fs::read_to_string(path) {
                        self.cache
                            .insert(module_path.to_string(), (path.clone(), source.clone()));
                        return Some(source);
                    }
                }
            }
        }

        None
    }
}

/// Remove `.` (`CurDir`) components so relative paths like `pkg/sub.lm` and
/// `./pkg/sub.lm` match uniformly against `.`.
fn normalize_cur_dir(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        if !matches!(comp, std::path::Component::CurDir) {
            out.push(comp.as_os_str());
        }
    }
    out
}

/// Strip Lumen source extensions (`.lm.md`, `.lumen.md`, `.lm`, `.lumen`), falling
/// back to the standard file stem for unrecognized extensions.
fn strip_lumen_extension(file_name: &str) -> &str {
    for ext in [".lm.md", ".lumen.md", ".lm", ".lumen"] {
        if let Some(stem) = file_name.strip_suffix(ext) {
            return stem;
        }
    }
    Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
}

/// Convert a root-relative path to `(dotted_module_name, is_bare_mod)`.
///
/// Collapses trailing `/mod` or `/main` segments to the parent directory name when
/// at least one parent segment is present.
fn module_name_from_rel_path(rel: &Path) -> Option<(String, bool)> {
    let mut segments: Vec<String> = Vec::new();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(s) => {
                segments.push(s.to_str()?.to_string());
            }
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    let last = segments.last_mut()?;
    let stem = strip_lumen_extension(last).to_string();
    if stem.is_empty() {
        return None;
    }
    *last = stem;

    let is_bare_mod = segments.len() == 1 && segments[0] == "mod";
    if segments.len() > 1 && matches!(segments.last().map(String::as_str), Some("mod" | "main")) {
        segments.pop();
    }

    if segments.is_empty() {
        None
    } else {
        Some((segments.join("."), is_bare_mod))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_module_name_strips_all_lumen_extensions() {
        let resolver = ModuleResolver::new(PathBuf::from("/workspace"));
        assert_eq!(
            resolver.entry_module_name(Path::new("/workspace/alpha.lm.md")),
            Some("alpha".to_string())
        );
        assert_eq!(
            resolver.entry_module_name(Path::new("/workspace/beta.lumen.md")),
            Some("beta".to_string())
        );
        assert_eq!(
            resolver.entry_module_name(Path::new("/workspace/gamma.lm")),
            Some("gamma".to_string())
        );
        assert_eq!(
            resolver.entry_module_name(Path::new("/workspace/delta.lumen")),
            Some("delta".to_string())
        );
    }

    #[test]
    fn entry_module_name_uses_best_root_and_collapses_mod_and_main() {
        let mut resolver = ModuleResolver::new(PathBuf::from("/proj"));
        resolver.add_root(PathBuf::from("/proj/src"));

        assert_eq!(
            resolver.entry_module_name(Path::new("/proj/src/pkg/sub.lm.md")),
            Some("pkg.sub".to_string())
        );
        assert_eq!(
            resolver.entry_module_name(Path::new("/proj/src/dirmod/mod.lumen.md")),
            Some("dirmod".to_string())
        );
        assert_eq!(
            resolver.entry_module_name(Path::new("/proj/src/dirmain/main.lumen")),
            Some("dirmain".to_string())
        );
        assert_eq!(
            resolver.entry_module_name(Path::new("/proj/src/main.lm")),
            Some("main".to_string())
        );

        // When source_dir itself is dirmod, prefer parent root so `dirmod/mod.lm` resolves to `dirmod`
        let mut dirmod_resolver = ModuleResolver::new(PathBuf::from("/proj/src/dirmod"));
        dirmod_resolver.add_root(PathBuf::from("/proj/src"));
        dirmod_resolver.add_root(PathBuf::from("/proj"));
        assert_eq!(
            dirmod_resolver.entry_module_name(Path::new("/proj/src/dirmod/mod.lm")),
            Some("dirmod".to_string())
        );
    }

    #[test]
    fn entry_module_name_falls_back_to_stripped_stem() {
        let resolver = ModuleResolver::new(PathBuf::from("/proj/src"));
        assert_eq!(
            resolver.entry_module_name(Path::new("/other/place/cycle_a.lm.md")),
            Some("cycle_a".to_string())
        );
        assert_eq!(
            resolver.entry_module_name(Path::new("standalone.lumen")),
            Some("standalone".to_string())
        );
    }
}
