#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanMode {
    Transform,
    Check,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetEncoding {
    Utf8,
    Cp949,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceEncoding {
    Auto,
    Utf8,
    Cp949,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymlinkPolicy {
    SkipWarn,
    Dereference,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionPolicy {
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnencodablePolicy {
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub target_encoding: TargetEncoding,
    pub source_encoding: SourceEncoding,
    pub exclude_macos_metadata: bool,
    pub extra_excludes: Vec<String>,
    pub symlink_policy: SymlinkPolicy,
    pub collision_policy: CollisionPolicy,
    pub unencodable_policy: UnencodablePolicy,
    pub strict: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            target_encoding: TargetEncoding::Utf8,
            source_encoding: SourceEncoding::Auto,
            exclude_macos_metadata: true,
            extra_excludes: Vec::new(),
            symlink_policy: SymlinkPolicy::SkipWarn,
            collision_policy: CollisionPolicy::Error,
            unencodable_policy: UnencodablePolicy::Error,
            strict: false,
        }
    }
}
