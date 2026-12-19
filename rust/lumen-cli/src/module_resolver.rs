//! Module resolution for Lumen imports.

//!
//! Local modules are searched first. Otherwise the first segment of an import
//! names a dependency declared in the importing package's `lumen.toml`, by its
//! unscoped name with `-` written as `_`: `@acme/http-utils` is
//! `import http_utils: get`, and `import http_utils.url: parse` reads its
//! `url` module. A package sees only the dependencies it declares.

use crate::config::{DependencySpec, LumenConfig};
use crate::lockfile::LockFile;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Source file extensions, in lookup order.
const EXTENSIONS: [&str; 4] = ["lm", "lumen", "lm.md", "lumen.md"];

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
    /// Why an imported dependency could not be used, if that caused the error.
    pub hint: Option<String>,
}

impl SourceFailure {
    pub fn render(&self) -> String {
        let mut out = lumen_compiler::format_error(&self.error, &self.source, &self.filename);
        if let Some(hint) = &self.hint {
            out.push_str(&format!("\nhint: {hint}\n"));
        }
        out
    }
}

/// Compile while preserving the source of errors in transitive imports.
pub fn compile_source_file_located(
    path: &Path,
    source: &str,
    allow_unstable: bool,
) -> Result<lumen_compiler::compiler::lir::LirModule, Box<SourceFailure>> {
    compile_source_file_with_packages(path, source, allow_unstable, HashMap::new())
}

/// Like [`compile_source_file_located`], with dependency directories (by manifest
/// key) that the caller has already resolved. Any other dependency is found from
/// its `path`, or from `lumen.lock` and the install directory, without network.
pub fn compile_source_file_with_packages(
    path: &Path,
    source: &str,
    allow_unstable: bool,
    located: HashMap<String, PathBuf>,
) -> Result<lumen_compiler::compiler::lir::LirModule, Box<SourceFailure>> {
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

    // Walk up from an absolute path, so this also works from inside `src/`.
    let project_root = std::path::absolute(path)
        .ok()
        .and_then(|p| find_project_root(p.parent()?));
    if let Some(project_root) = project_root {
        resolver.packages = Some(Packages::new(project_root, located));
    }

    let entry_module = resolver.entry_module_name(path);
    let resolver = RefCell::new(resolver);
    let resolve_import = |importer: Option<&str>, module_path: &str| {
        resolver.borrow_mut().resolve_from(importer, module_path)
    };

    let opts = lumen_compiler::CompileOptions {
        allow_unstable,
        entry_module,
        ..Default::default()
    };
    lumen_compiler::compile_with_importer(source, &resolve_import, &opts).map_err(|pair| {
        let (error, origin) = *pair;
        let (path, source) = origin
            .and_then(|key| resolver.borrow_mut().cache.remove(&key))
            .unwrap_or_else(|| (path.to_path_buf(), source.to_owned()));
        let hint = resolver.borrow().hint_for(&error);
        Box::new(SourceFailure {
            hint,
            error,
            filename: path.display().to_string(),
            source,
        })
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
    /// The project whose dependencies can be imported, if there is one.
    packages: Option<Packages>,
}

impl ModuleResolver {
    /// Create a new module resolver rooted at `base_dir`.
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            search_roots: vec![base_dir],
            cache: HashMap::new(),
            packages: None,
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

        for root in &self.search_roots {
            if let Some(path) = find_module(root, module_path) {
                if let Ok(source) = std::fs::read_to_string(&path) {
                    self.cache
                        .insert(module_path.to_string(), (path, source.clone()));
                    return Some(source);
                }
            }
        }

        None
    }

    /// Resolve an import written in `importer`, returning a key unique to the
    /// resolved file and its source.
    fn resolve_from(
        &mut self,
        importer: Option<&str>,
        module_path: &str,
    ) -> Option<(String, String)> {
        let importer = importer.and_then(|key| {
            let package = self.packages.as_ref()?.modules.get(key)?.clone();
            let dir = self.cache.get(key)?.0.parent()?.to_path_buf();
            Some((package, dir))
        });

        // The project's own modules win over its dependencies.
        if importer.is_none() {
            if let Some(source) = self.resolve(module_path) {
                return Some((module_path.to_string(), source));
            }
        }

        let packages = self.packages.as_mut()?;
        let (path, package) = packages.find(importer, module_path)?;
        let source = std::fs::read_to_string(&path).ok()?;
        let key = packages.key_for(&package, &path);
        self.cache.insert(key.clone(), (path, source.clone()));
        Some((key, source))
    }

    fn hint_for(&self, error: &lumen_compiler::CompileError) -> Option<String> {
        let lumen_compiler::CompileError::Resolve(errors) = error else {
            return None;
        };
        let unavailable = &self.packages.as_ref()?.unavailable;
        errors.iter().find_map(|e| match e {
            lumen_compiler::compiler::resolve::ResolveError::ModuleNotFound { module, .. } => {
                unavailable.get(module.split('.').next()?).cloned()
            }
            _ => None,
        })
    }
}

/// Find the source file for a dotted module path under `root`.
fn find_module(root: &Path, module_path: &str) -> Option<PathBuf> {
    let fs_path = module_path.replace('.', "/");
    let stems = [
        fs_path.clone(),
        format!("{fs_path}/mod"),
        format!("{fs_path}/main"),
    ];
    stems.iter().find_map(|stem| find_stem(root, stem))
}

fn find_stem(root: &Path, stem: &str) -> Option<PathBuf> {
    EXTENSIONS
        .iter()
        .map(|ext| root.join(format!("{stem}.{ext}")))
        .find(|p| p.is_file())
}

/// The name a dependency is imported by: its unscoped name, `-` written `_`.
pub fn import_name(dependency: &str) -> String {
    dependency
        .rsplit('/')
        .next()
        .unwrap_or(dependency)
        .replace('-', "_")
}

/// A package reached through an import.
#[derive(Debug, Clone)]
struct Package {
    name: String,
    dir: PathBuf,
}

/// Locates the packages a project's imports refer to.
struct Packages {
    root: PathBuf,
    located: HashMap<String, PathBuf>,
    lock: LockFile,
    /// Module key to the dependency that module belongs to.
    modules: HashMap<String, Package>,
    /// Import name to why that dependency cannot be used.
    unavailable: HashMap<String, String>,
}

impl Packages {
    fn new(root: PathBuf, located: HashMap<String, PathBuf>) -> Self {
        let lock = LockFile::load(&root.join("lumen.lock")).unwrap_or_default();
        Self {
            root,
            located,
            lock,
            modules: HashMap::new(),
            unavailable: HashMap::new(),
        }
    }

    /// Find an import that is not a project-local module. `importer` is the
    /// dependency and directory of the importing file, or None for the project.
    fn find(
        &mut self,
        importer: Option<(Package, PathBuf)>,
        module_path: &str,
    ) -> Option<(PathBuf, Package)> {
        let (first, rest) = match module_path.split_once('.') {
            Some((first, rest)) => (first, Some(rest)),
            None => (module_path, None),
        };

        let from = match &importer {
            Some((package, file_dir)) => {
                let roots = [
                    file_dir.clone(),
                    package.dir.join("src"),
                    package.dir.clone(),
                ];
                if let Some(path) = roots.iter().find_map(|r| find_module(r, module_path)) {
                    return Some((path, package.clone()));
                }
                if first == import_name(&package.name) {
                    return Some((module_in(&package.dir, rest)?, package.clone()));
                }
                package.dir.clone()
            }
            None => self.root.clone(),
        };

        let config = LumenConfig::load_from(&from.join("lumen.toml")).ok()?;
        let mut matches: Vec<(&String, &DependencySpec)> = config.dependencies.iter().collect();
        if importer.is_none() {
            matches.extend(config.dev_dependencies.iter());
        }
        matches.retain(|(name, _)| import_name(name) == first);
        matches.sort_by(|a, b| a.0.cmp(b.0));
        matches.dedup_by(|a, b| a.0 == b.0);

        let (name, spec) = match matches.as_slice() {
            [] => return None,
            [only] => *only,
            several => {
                let names: Vec<&str> = several.iter().map(|(n, _)| n.as_str()).collect();
                self.unavailable.insert(
                    first.to_string(),
                    format!(
                        "`{first}` is ambiguous between dependencies {}",
                        names.join(", ")
                    ),
                );
                return None;
            }
        };

        let Some(dir) = self
            .locate(name, spec, &from)
            .filter(|dir| dir.join("lumen.toml").is_file())
        else {
            self.unavailable.insert(
                first.to_string(),
                format!("dependency '{name}' is declared but not installed; run `wares install`"),
            );
            return None;
        };
        let package = Package {
            name: name.clone(),
            dir,
        };
        Some((module_in(&package.dir, rest)?, package))
    }

    fn locate(&self, name: &str, spec: &DependencySpec, from: &Path) -> Option<PathBuf> {
        if let Some(dir) = self.located.get(name) {
            return Some(dir.clone());
        }
        if let DependencySpec::Path { path } = spec {
            return Some(from.join(path));
        }
        let locked = self.lock.get_package(name)?;
        let registry_dir = crate::wares::ops::registry_dir_for(&self.root);
        if let Some(path) = locked.get_path() {
            Some(self.root.join(path))
        } else if let Some((url, rev)) = locked.parse_git_source() {
            Some(crate::wares::ops::git_install_dir(
                &registry_dir,
                &url,
                &rev,
            ))
        } else {
            Some(crate::wares::ops::registry_install_dir(
                &registry_dir,
                name,
                &locked.version,
            ))
        }
    }

    /// A key for `path`, a module of `package`, that no local module can have.
    fn key_for(&mut self, package: &Package, path: &Path) -> String {
        let rel = path
            .strip_prefix(package.dir.join("src"))
            .or_else(|_| path.strip_prefix(&package.dir))
            .ok()
            .and_then(module_name_from_rel_path)
            .map(|(name, _)| name)
            .unwrap_or_else(|| path.display().to_string());
        let mut key = format!("dep:{}.{rel}", package.name);
        // Two directories under one name (or `src/x` beside `x`) stay distinct.
        if self.modules.get(&key).is_some_and(|p| p.dir != package.dir) {
            key = format!("{key}@{}", package.dir.display());
        }
        self.modules.insert(key.clone(), package.clone());
        key
    }
}

/// The module `rest` of the package at `dir`, or its entry module for None:
/// `[package.lib] path`, else `lib`, `mod` or `main` in `src/` or the root.
fn module_in(dir: &Path, rest: Option<&str>) -> Option<PathBuf> {
    let roots = [dir.join("src"), dir.to_path_buf()];
    if let Some(rest) = rest {
        return roots.iter().find_map(|r| find_module(r, rest));
    }
    let declared = LumenConfig::load_from(&dir.join("lumen.toml"))
        .ok()
        .and_then(|c| c.package?.lib?.path);
    if let Some(path) = declared {
        return Some(dir.join(path)).filter(|p| p.is_file());
    }
    roots.iter().find_map(|root| {
        ["lib", "mod", "main"]
            .iter()
            .find_map(|stem| find_stem(root, stem))
    })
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
