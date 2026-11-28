// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const REST_VERSION_SUFFIX: &str = "/api/v3";
const GRAPHQL_VERSION_SUFFIX: &str = "/api/graphql";

pub(super) fn graphql_url(api: &str) -> String {
    match api.strip_suffix(REST_VERSION_SUFFIX) {
        Some(root) => format!("{root}{GRAPHQL_VERSION_SUFFIX}"),
        None => format!("{api}/graphql"),
    }
}

#[cfg(test)]
mod tests {
    use super::graphql_url;

    #[test]
    fn the_graphql_endpoint_follows_the_rest_endpoint() {
        for (api, graphql) in [
            ("https://api.github.com", "https://api.github.com/graphql"),
            ("https://h/api/v3", "https://h/api/graphql"),
            ("https://api.x.ghe.com", "https://api.x.ghe.com/graphql"),
        ] {
            assert_eq!(graphql_url(api), graphql);
        }
    }
}
