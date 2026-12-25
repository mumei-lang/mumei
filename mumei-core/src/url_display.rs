/// Remove URL userinfo, query and fragment for display. Leave other values unchanged.
pub fn sanitize_url_value(value: &str) -> String {
    sanitize_url(value).unwrap_or_else(|| value.to_owned())
}

/// Return a sanitized display value only for standalone URLs.
pub fn sanitize_url(value: &str) -> Option<String> {
    let trimmed_value = value.trim();
    if !is_standalone_url(trimmed_value) {
        return None;
    }
    let scheme_end = trimmed_value
        .find("://")
        .expect("standalone URL has a scheme separator");
    let authority_start = scheme_end + 3;
    let authority_end = trimmed_value[authority_start..]
        .find(['/', '?', '#'])
        .map(|offset| authority_start + offset)
        .unwrap_or(trimmed_value.len());
    let authority = &trimmed_value[authority_start..authority_end];
    let host = authority
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(authority);
    let suffix = &trimmed_value[authority_end..];
    let suffix_end = suffix.find(['?', '#']).unwrap_or(suffix.len());
    let suffix = &suffix[..suffix_end];
    let host_port = if host.starts_with('[') {
        host.split_once(']')
            .map_or("", |(_, after_brackets)| after_brackets)
    } else {
        host
    };
    if host_port
        .split_once(':')
        .is_some_and(|(_, port)| !port.bytes().all(|byte| byte.is_ascii_digit()))
    {
        if let Some((_, remote)) = suffix.rsplit_once('@') {
            return Some(format!("{}{remote}", &trimmed_value[..authority_start]));
        }
    }
    Some(format!(
        "{}{}{}",
        &trimmed_value[..authority_start],
        host,
        suffix
    ))
}

fn is_standalone_url(value: &str) -> bool {
    let Some((scheme, _)) = value.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic())
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '.' | '-')
        })
}
