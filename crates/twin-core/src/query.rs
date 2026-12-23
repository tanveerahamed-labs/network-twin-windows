//! Bounded queries against a selected immutable answer and its permitted
//! evidence. No sorting, I/O or unrestricted index on the request path.
use crate::{
    Audience, Member, Role, Span,
    reason::{Detail, Inspection},
};

impl Inspection {
    pub fn lookup_member(&self, key: &Member) -> Option<&Detail> {
        let index = self.members.binary_search_by(|d| d.member.cmp(key)).ok()?;
        self.members.get(index)
    }
    pub fn lookup_workloads(&self, key: &Member) -> Option<&[String]> {
        if self.scope != Audience::Full {
            return None;
        }
        self.lookup_member(key).map(|d| d.workloads.as_slice())
    }
    pub fn event_page(&self, start: usize, count: usize) -> Option<&[String]> {
        if self.scope != Audience::Full || !(1..=256).contains(&count) {
            return None;
        }
        let ids = &self.field("events")?.values;
        ids.get(start..start.checked_add(count)?.min(ids.len()))
    }
    /// Raw cell ranges are available only in the original observation.
    pub fn cell_span(&self, role: Role, ordinal: u32, column: usize) -> Option<&Span> {
        if !self.scope.roles().contains(&role) {
            return None;
        }
        let sheet = self.sources.get(&role)?;
        if sheet.unbound.is_some() || sheet.sha256.is_empty() {
            return None;
        }
        let locator = sheet.lines.get(ordinal.checked_sub(1)? as usize)?;
        if locator.cells.len() != role.header().split(',').count() {
            return None;
        }
        locator.cells.get(column)
    }
}
