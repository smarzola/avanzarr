#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Public,
    Authenticated,
    Authentication,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
    Patch,
}

impl Method {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
            Self::Patch => "PATCH",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParameterLocation {
    Path,
    Query,
    Header,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BodySupport {
    None,
    Optional,
    Required,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Parameter {
    pub(crate) name: &'static str,
    pub(crate) location: ParameterLocation,
    pub(crate) required: bool,
    pub(crate) repeated: bool,
    pub(crate) constant: Option<&'static str>,
}

impl Parameter {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    #[must_use]
    pub const fn location(&self) -> ParameterLocation {
        self.location
    }

    #[must_use]
    pub const fn is_required(&self) -> bool {
        self.required
    }

    #[must_use]
    pub const fn is_repeated(&self) -> bool {
        self.repeated
    }

    #[must_use]
    pub const fn constant(&self) -> Option<&'static str> {
        self.constant
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Operation {
    pub(crate) id: &'static str,
    pub(crate) method: Method,
    pub(crate) path: &'static str,
    pub(crate) summary: &'static str,
    pub(crate) tag: &'static str,
    pub(crate) access: Access,
    pub(crate) mutation: bool,
    pub(crate) body: BodySupport,
    pub(crate) streaming: bool,
    pub(crate) evidence: &'static str,
    pub(crate) availability: &'static str,
    pub(crate) parameters: &'static [Parameter],
}

impl Operation {
    #[must_use]
    pub const fn id(&self) -> &'static str {
        self.id
    }

    #[must_use]
    pub const fn method(&self) -> Method {
        self.method
    }

    #[must_use]
    pub const fn path(&self) -> &'static str {
        self.path
    }

    #[must_use]
    pub const fn summary(&self) -> &'static str {
        self.summary
    }

    #[must_use]
    pub const fn tag(&self) -> &'static str {
        self.tag
    }

    #[must_use]
    pub const fn access(&self) -> Access {
        self.access
    }

    #[must_use]
    pub const fn is_mutation(&self) -> bool {
        self.mutation
    }

    #[must_use]
    pub const fn allows_body(&self) -> bool {
        !matches!(self.body, BodySupport::None)
    }

    #[must_use]
    pub const fn requires_body(&self) -> bool {
        matches!(self.body, BodySupport::Required)
    }

    #[must_use]
    pub const fn is_streaming(&self) -> bool {
        self.streaming
    }

    #[must_use]
    pub const fn evidence(&self) -> &'static str {
        self.evidence
    }

    #[must_use]
    pub const fn availability(&self) -> &'static str {
        self.availability
    }

    #[must_use]
    pub const fn parameters(&self) -> &'static [Parameter] {
        self.parameters
    }
}

include!(concat!(env!("OUT_DIR"), "/operations_generated.rs"));

pub fn operations() -> impl Iterator<Item = &'static Operation> {
    READ_OPERATIONS.iter().chain(write_operations())
}

#[cfg(feature = "write")]
fn write_operations() -> &'static [Operation] {
    WRITE_OPERATIONS
}

#[cfg(not(feature = "write"))]
fn write_operations() -> &'static [Operation] {
    &[]
}

pub fn callable_operations() -> impl Iterator<Item = &'static Operation> {
    operations().filter(|operation| operation.access != Access::Authentication)
}

#[must_use]
pub fn find_operation(id: &str) -> Option<&'static Operation> {
    callable_operations().find(|operation| operation.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_inventory_is_complete() {
        assert_eq!(SOURCE_OPERATION_COUNT, 72);
        assert_eq!(SOURCE_MUTATION_COUNT, 16);
    }

    #[test]
    fn build_inventory_respects_write_feature() {
        let mutations = operations().filter(|op| op.mutation).count();
        if cfg!(feature = "write") {
            assert_eq!(mutations, 16);
        } else {
            assert_eq!(mutations, 0);
            assert!(find_operation("placeOrder").is_none());
        }
    }

    #[test]
    fn operation_ids_are_unique() {
        let mut ids = operations()
            .map(|operation| operation.id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), operations().count());
    }
}
