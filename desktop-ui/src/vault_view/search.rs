use super::OpenVault;
pub(super) use pvault_search::expired;
pub(super) struct Query(pvault_search::Query);
impl Query {
    pub fn parse(input: &str) -> Self {
        Self(pvault_search::Query::parse(input))
    }
    pub fn matches(&self, v: &OpenVault, i: usize) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let row = &v.rows[i];
        let Some(e) = v.file.database.root().entry_by_uuid(row.id) else {
            return false;
        };
        let group = v
            .folders
            .iter()
            .find(|f| f.id == row.group)
            .map_or("", |f| f.name.as_str());
        self.0.matches(
            &pvault_search::Row {
                title: &row.title,
                user: &row.user,
                url: &row.url,
                group,
            },
            e,
        )
    }
}
