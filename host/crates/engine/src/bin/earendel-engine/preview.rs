use std::path::Path;

/// Security.framework resolves the login keychain relative to HOME.
pub(super) fn account<'a>(home: &'a Path, support: &Path) -> Option<&'a Path> {
    let suffix = Path::new("Library/Application Support/Earendel Preview 0.8/Home");
    if !home.is_absolute()
        || !home.ends_with(suffix)
        || home
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        || support != home.join("Library/Application Support/Earendel")
    {
        return None;
    }
    home.ancestors()
        .nth(suffix.components().count())
        .filter(|p| p.parent().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_pinned_preview_may_resolve_the_account_keychain() {
        let user = Path::new("/Users/person");
        let preview = user.join("Library/Application Support/Earendel Preview 0.8/Home");
        let support = preview.join("Library/Application Support/Earendel");
        assert_eq!(account(&preview, &support), Some(user));
        assert_eq!(
            account(&preview, &user.join("Library/Application Support/Earendel")),
            None
        );
        assert_eq!(account(user, &support), None);
        assert_eq!(account(Path::new("relative"), &support), None);
    }
}
