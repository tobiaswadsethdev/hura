//! Images in a pull request's description and its conversation.
//!
//! A pull request's text is Markdown, which names an image by URL, and the
//! window loads nothing from the network. So an image is fetched here, as a
//! Jira ticket's is, by [`pull_image`] -- and only from the forge's own image
//! hosts: an image a pull request's author pointed at anywhere else stays its
//! alt text, as it would if it were a working-copy file that is not there.
//!
//! **GitHub** keeps a private repository's images private: an upload's URL,
//! `github.com/user-attachments/assets/{uuid}`, answers only to a signed-in
//! browser, and an API token is not one. What GitHub gives the API instead is
//! the text rendered as HTML, whose images point at
//! `private-user-images.githubusercontent.com` with a signature in the query
//! that lasts a few minutes. [`signed`] puts those in place of the URLs the
//! author's Markdown names, matched by the upload's id, which both carry.
//!
//! **GHE.com** does the same on its own host: an upload is
//! `{host}/user-attachments/assets/{uuid}`, which sends anybody not signed in
//! to the login page, and the HTML points at `objects-origin.{host}`, signed
//! for five minutes, which hands over to a blob store with a signature of its
//! own (measured 2026-12-18). The handover is followed, with no token.
//!
//! **GitHub Enterprise Server** keeps uploads on the server itself, under
//! `/user-attachments/` or `/storage/user/`, behind the same sign-in as the
//! rest of it; those are asked for with the tracker's token, which goes to
//! no host but the server it is for.
//!
//! **Azure DevOps** keeps an upload as an attachment of the pull request, at
//! a `dev.azure.com` URL that takes the same token as everything else.
//!
//! Either forge may have the image as an HTML `<img>` tag rather than as
//! Markdown -- GitHub's editor writes one for every paste -- and the clients
//! draw Markdown with HTML left out, so [`html_images`] makes each tag the
//! Markdown it means.
//!
//! **People's pictures** are read the same way, by [`avatar`], from where
//! each tracker keeps them (measured 2026-12-17): GitHub on
//! `avatars.githubusercontent.com`, public; a GHE.com host under its own
//! `/avatars/`, with a signature in the query that changes on every read; a
//! server under its own `/avatars/` or on an `avatars.` host of its own; Jira
//! Cloud on Atlassian's public avatar host, or Gravatar; Azure DevOps under
//! the organisation, which wants the token, and a token that can read code
//! is refused there (401), so whether those show depends on the token.

use super::issue::{Image, image_of};
use super::{Kind, Source, Stored, azure_auth, get_bytes, github_web, jira_auth, jira_site};

/// One image in a pull request's text, by the URL it names there. Refused
/// unless it is on one of the forge's own image hosts; the token goes only to
/// the host it is the token for.
pub fn pull_image(stored: &Stored, url: &str) -> Result<Image, String> {
    let token = super::pull::token_of(stored)?;
    let source = &stored.source;
    let (host, path) = split(url).ok_or_else(|| format!("`{url}` is not an https address"))?;
    let auth = match source.kind {
        Kind::GitHub if github_host(&host, path) || signed_host(source, &host) => String::new(),
        Kind::GitHub if enterprise_upload(source, &host, path) => format!("Bearer {token}"),
        Kind::AzureDevOps if azure_attachment(&host, path, source.org.as_deref()) => {
            azure_auth(token)
        }
        _ => {
            return Err(format!(
                "{url} is not one of {}'s own images, and only those are read here",
                source.kind.label()
            ));
        }
    };
    image_of(&get_bytes(url, &auth)?)
}

/// A person's picture, by the address their [`Person::avatar`] names.
/// Refused unless it is where the tracker keeps people's pictures; the token
/// goes only to the tracker's own host, and only where it is wanted.
///
/// [`Person::avatar`]: super::IssuePerson::avatar
pub fn avatar(stored: &Stored, url: &str) -> Result<Image, String> {
    let source = &stored.source;
    if let Some(problem) = source.problem() {
        return Err(problem);
    }
    let token = || {
        stored
            .token
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| format!("{}: no token yet", source.name))
    };
    let (host, path) = split(url).ok_or_else(|| format!("`{url}` is not an https address"))?;
    let auth = match source.kind {
        Kind::GitHub if host == "avatars.githubusercontent.com" => String::new(),
        Kind::GitHub if enterprise_avatar(source, &host, path) => format!("Bearer {}", token()?),
        Kind::AzureDevOps if azure_avatar(&host, path, source.org.as_deref()) => {
            azure_auth(token()?)
        }
        Kind::Jira if atlassian_avatar(&host, path) => String::new(),
        Kind::Jira
            if own_host(jira_site(source)).is_some_and(|own| own == host)
                && jira_avatar_path(path) =>
        {
            jira_auth(source, token()?)
        }
        _ => {
            return Err(format!(
                "{url} is not where {} keeps people's pictures, and only those are read here",
                source.kind.label()
            ));
        }
    };
    image_of(&get_bytes(url, &auth)?)
}

/// A site's host, lowercased, from its address.
fn own_host(site: &str) -> Option<String> {
    split(&format!("{}/", site.trim_end_matches('/'))).map(|(host, _)| host)
}

/// A picture on the tracker's own GitHub Enterprise host: under its
/// `/avatars/`, or on its `avatars.` host where the server keeps them apart.
fn enterprise_avatar(source: &Source, host: &str, path: &str) -> bool {
    if source.site.is_none() || path.contains("..") {
        return false;
    }
    let Some(own) = own_host(&github_web(source)) else {
        return false;
    };
    (host == own && path.starts_with("/avatars/")) || host == format!("avatars.{own}")
}

/// A profile picture in the tracker's own organisation.
fn azure_avatar(host: &str, path: &str, org: Option<&str>) -> bool {
    let Some(org) = org.filter(|o| !o.is_empty()) else {
        return false;
    };
    let rest = if host == "dev.azure.com" {
        match path
            .strip_prefix('/')
            .and_then(|p| p.split_once('/'))
            .filter(|(first, _)| first.eq_ignore_ascii_case(org))
        {
            Some((_, rest)) => rest,
            None => return false,
        }
    } else if host.eq_ignore_ascii_case(&format!("{org}.visualstudio.com")) {
        path.trim_start_matches('/')
    } else {
        return false;
    };
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    !path.contains("..")
        && (path.starts_with("_apis/GraphProfile/MemberAvatars/")
            || path == "_api/_common/identityImage")
}

/// Atlassian's public avatar host, in any of its regions, and Gravatar, which
/// a Jira Cloud site may ask first.
fn atlassian_avatar(host: &str, path: &str) -> bool {
    (host.starts_with("avatar-management--avatars.") && host.ends_with(".prod.public.atl-paas.net"))
        || (host == "secure.gravatar.com" && path.starts_with("/avatar/"))
}

/// Where a Jira site of its own serves pictures, behind its sign-in.
fn jira_avatar_path(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    !path.contains("..") && (path == "/secure/useravatar" || path.contains("/universal_avatar/"))
}

/// `https://host/path`: the host, lowercased, and the path from its slash,
/// or nothing for an address that is not https or has a user in it.
fn split(url: &str) -> Option<(String, &str)> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return None;
    }
    Some((authority.to_ascii_lowercase(), path))
}

/// GitHub's own image hosts. None of them is sent the token: a signed URL
/// needs none, and the others are public.
fn github_host(host: &str, path: &str) -> bool {
    match host {
        "private-user-images.githubusercontent.com"
        | "user-images.githubusercontent.com"
        | "camo.githubusercontent.com" => true,
        // A public repository's upload, which redirects to a signed URL.
        "github.com" => path.starts_with("/user-attachments/assets/"),
        _ => false,
    }
}

/// Where a GHE.com host keeps its uploads, at addresses it signs: no token
/// goes there.
fn signed_host(source: &Source, host: &str) -> bool {
    source.site.is_some()
        && own_host(&github_web(source)).is_some_and(|own| host == format!("objects-origin.{own}"))
}

/// An upload on the tracker's own GitHub Enterprise Server.
fn enterprise_upload(source: &Source, host: &str, path: &str) -> bool {
    if source.site.is_none() {
        return false;
    }
    let web = github_web(source);
    let Some((own, _)) = split(&format!("{web}/")) else {
        return false;
    };
    host == own
        && (path.starts_with("/user-attachments/") || path.starts_with("/storage/user/"))
        && !path.contains("..")
}

/// An attachment of a pull request in the tracker's own organisation.
fn azure_attachment(host: &str, path: &str, org: Option<&str>) -> bool {
    let Some(org) = org.filter(|o| !o.is_empty()) else {
        return false;
    };
    let rest = if host == "dev.azure.com" {
        let Some(rest) = path
            .strip_prefix('/')
            .and_then(|p| p.split_once('/'))
            .filter(|(first, _)| first.eq_ignore_ascii_case(org))
            .map(|(_, rest)| rest)
        else {
            return false;
        };
        rest
    } else if host.eq_ignore_ascii_case(&format!("{org}.visualstudio.com")) {
        path.trim_start_matches('/')
    } else {
        return false;
    };
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    path.contains("/_apis/git/repositories/")
        && path.contains("/pullRequests/")
        && path.contains("/attachments/")
        && !path.contains("..")
}

/// Every `<img>` tag outside a code block, as the Markdown image it means.
pub(super) fn html_images(markdown: &str) -> String {
    if !markdown.contains("<img") && !markdown.contains("<IMG") {
        return markdown.to_string();
    }
    let mut out = String::with_capacity(markdown.len());
    let mut fenced = false;
    for line in markdown.split_inclusive('\n') {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
        }
        if fenced {
            out.push_str(line);
        } else {
            out.push_str(&tags_to_markdown(line));
        }
    }
    out
}

fn tags_to_markdown(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.to_ascii_lowercase().find("<img") {
        let Some(end) = rest[at..].find('>') else {
            break;
        };
        let tag = &rest[at..at + end + 1];
        out.push_str(&rest[..at]);
        // A source that would not stay one Markdown link target stays a tag.
        let src = attr(tag, "src")
            .filter(|s| !s.chars().any(|c| c.is_whitespace() || c == '(' || c == ')'));
        match src {
            Some(src) => {
                let alt = attr(tag, "alt").unwrap_or_default();
                let alt: String = alt.chars().filter(|c| !matches!(c, '[' | ']')).collect();
                out.push_str(&format!("![{alt}]({src})"));
            }
            None => out.push_str(tag),
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

/// An HTML attribute's value, quoted either way, with the entities a URL
/// picks up unescaped.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        // A whole attribute name: `src`, not the end of `data-src`.
        let before = lower[..at].chars().last();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let after = lower[from..].trim_start();
        let Some(after) = after.strip_prefix('=') else {
            continue;
        };
        let after = after.trim_start();
        let start = tag.len() - after.len();
        let quote = after.chars().next()?;
        let value = if quote == '"' || quote == '\'' {
            let inner = &tag[start + 1..];
            &inner[..inner.find(quote)?]
        } else {
            let end = after
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(after.len());
            &tag[start..start + end]
        };
        let value = value
            .replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'");
        return Some(value);
    }
    None
}

/// The author's Markdown with each GitHub upload it names replaced by the
/// signed URL GitHub's own rendering of it has, where it has one: on
/// `private-user-images.githubusercontent.com` for github.com, on
/// `objects-origin.{host}` for a GHE.com host.
pub(super) fn signed(markdown: &str, html: &str) -> String {
    let srcs = srcs(html);
    let mut out = markdown.to_string();
    for (url, host) in uploads(markdown) {
        let Some(id) = url.rsplit('/').next().filter(|id| id.len() >= 16) else {
            continue;
        };
        let signer = if host == "github.com" {
            "private-user-images.githubusercontent.com".to_string()
        } else {
            format!("objects-origin.{host}")
        };
        // The signed URL's file is `{n}-{id}.{ext}`.
        if let Some(to) = srcs.iter().find(|s| {
            split(s).is_some_and(|(h, path)| {
                h == signer
                    && path
                        .split('?')
                        .next()
                        .and_then(|p| p.rsplit('/').next())
                        .is_some_and(|file| file.contains(id))
            })
        }) {
            out = out.replace(&url, to);
        }
    }
    out
}

/// The `src` of every `<img>` in some HTML.
fn srcs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = lower[from..].find("<img") {
        let at = from + found;
        let Some(end) = html[at..].find('>') else {
            break;
        };
        if let Some(src) = attr(&html[at..at + end + 1], "src") {
            out.push(src);
        }
        from = at + end + 1;
    }
    out
}

/// GitHub upload URLs named in some Markdown, with their hosts: the current
/// form, `{host}/user-attachments/assets/{uuid}`, and the one before it,
/// `{host}/{owner}/{repo}/assets/{user}/{uuid}`.
fn uploads(markdown: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut rest = markdown;
    while let Some(at) = rest.find("https://") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | '"' | '\'' | '>' | '<' | ']'))
            .unwrap_or(tail.len());
        let url = &tail[..end];
        if let Some((host, path)) = split(url) {
            let is_upload = path.starts_with("/user-attachments/assets/")
                || path.split('/').nth(3) == Some("assets");
            if is_upload && !out.iter().any(|(u, _)| u == url) {
                out.push((url.to_string(), host));
            }
        }
        rest = &tail[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_img_tag_becomes_the_markdown_image_it_means() {
        let md = "Before\n<img width=\"500\" alt=\"Login page\" src=\"https://github.com/user-attachments/assets/0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b\" />\nafter";
        assert_eq!(
            html_images(md),
            "Before\n![Login page](https://github.com/user-attachments/assets/0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b)\nafter"
        );
        // In a code block it is code.
        let code = "```html\n<img src=\"https://x.example/a.png\">\n```\n";
        assert_eq!(html_images(code), code);
        // `data-src` is not `src`; a tag with no `src` stays as it was.
        assert_eq!(html_images("<img data-src=\"a\">"), "<img data-src=\"a\">");
    }

    #[test]
    fn a_github_upload_is_given_its_signed_address() {
        let id = "0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b";
        let md = format!(
            "![shot](https://github.com/user-attachments/assets/{id})\n![other](https://example.com/x.png)"
        );
        let html = format!(
            "<p><a href=\"x\"><img src=\"https://private-user-images.githubusercontent.com/1/2-{id}.png?jwt=a.b.c&amp;x=1\" alt=\"shot\"></a></p>"
        );
        assert_eq!(
            signed(&md, &html),
            format!(
                "![shot](https://private-user-images.githubusercontent.com/1/2-{id}.png?jwt=a.b.c&x=1)\n![other](https://example.com/x.png)"
            )
        );
        // No rendering, or none signed: as written.
        assert_eq!(signed(&md, ""), md);
    }

    /// A GHE.com host's upload, signed on its own `objects-origin`, and not
    /// on anybody else's.
    #[test]
    fn a_ghe_com_upload_is_given_its_signed_address() {
        let id = "7c3e9a10-5b2d-4f6e-9a81-2d4c6b8e0f13";
        let md = format!("![tab](https://octo.ghe.com/user-attachments/assets/{id})");
        let html = |host: &str| {
            format!(
                "<p><img src=\"https://{host}/github-production-user-asset-6210df/7/20-{id}.png?X-Amz-Expires=300&amp;X-Amz-Signature=ab\" alt=\"tab\"></p>"
            )
        };
        assert_eq!(
            signed(&md, &html("objects-origin.octo.ghe.com")),
            format!(
                "![tab](https://objects-origin.octo.ghe.com/github-production-user-asset-6210df/7/20-{id}.png?X-Amz-Expires=300&X-Amz-Signature=ab)"
            )
        );
        assert_eq!(signed(&md, &html("objects-origin.other.ghe.com")), md);
        assert_eq!(
            signed(&md, &html("private-user-images.githubusercontent.com")),
            md
        );

        let ghe = Source {
            kind: Kind::GitHub,
            site: Some("https://Octo.ghe.com/".into()),
            ..Default::default()
        };
        assert!(signed_host(&ghe, "objects-origin.octo.ghe.com"));
        assert!(!signed_host(&ghe, "objects-origin.other.ghe.com"));
        assert!(!signed_host(&ghe, "octo.ghe.com"));
        let cloud = Source {
            kind: Kind::GitHub,
            ..Default::default()
        };
        assert!(!signed_host(&cloud, "objects-origin.github.com"));
    }

    #[test]
    fn a_picture_is_read_only_from_where_the_tracker_keeps_them() {
        let source = |kind, site: Option<&str>| Source {
            kind,
            site: site.map(String::from),
            org: Some("contoso".into()),
            ..Default::default()
        };
        let on = |s: &Source, u: &str| -> bool {
            let Some((host, path)) = split(u) else {
                return false;
            };
            match s.kind {
                Kind::GitHub => {
                    host == "avatars.githubusercontent.com" || enterprise_avatar(s, &host, path)
                }
                Kind::AzureDevOps => azure_avatar(&host, path, s.org.as_deref()),
                Kind::Jira => {
                    atlassian_avatar(&host, path)
                        || (own_host(jira_site(s)).is_some_and(|own| own == host)
                            && jira_avatar_path(path))
                }
                Kind::Fizzy => false,
            }
        };

        let cloud = source(Kind::GitHub, None);
        assert!(on(
            &cloud,
            "https://avatars.githubusercontent.com/u/1?s=64&v=4"
        ));
        assert!(!on(&cloud, "https://github.com/avatars/u/1"));
        assert!(!on(&cloud, "https://evil.example/u/1"));

        let ghe = source(Kind::GitHub, Some("https://octo.ghe.com"));
        assert!(on(&ghe, "https://octo.ghe.com/avatars/u/12?s=64&token=abc"));
        assert!(!on(&ghe, "https://octo.ghe.com/octo/repo"));
        assert!(!on(&ghe, "https://other.ghe.com/avatars/u/12"));
        let server = source(Kind::GitHub, Some("https://github.example.com/"));
        assert!(on(&server, "https://avatars.github.example.com/u/3"));
        assert!(!on(
            &server,
            "https://avatars.github.example.com.evil.example/u/3"
        ));

        let azure = source(Kind::AzureDevOps, None);
        assert!(on(
            &azure,
            "https://dev.azure.com/contoso/_apis/GraphProfile/MemberAvatars/aad.abc"
        ));
        assert!(on(
            &azure,
            "https://dev.azure.com/Contoso/_api/_common/identityImage?id=1"
        ));
        assert!(on(
            &azure,
            "https://contoso.visualstudio.com/_api/_common/identityImage?id=1"
        ));
        assert!(!on(
            &azure,
            "https://dev.azure.com/fabrikam/_apis/GraphProfile/MemberAvatars/aad.abc"
        ));
        assert!(!on(
            &azure,
            "https://dev.azure.com/contoso/_apis/git/repositories"
        ));

        let jira = source(Kind::Jira, Some("https://example.atlassian.net"));
        assert!(on(
            &jira,
            "https://avatar-management--avatars.us-west-2.prod.public.atl-paas.net/a/b/48"
        ));
        assert!(on(
            &jira,
            "https://secure.gravatar.com/avatar/5d4c?s=48&d=404"
        ));
        assert!(on(
            &jira,
            "https://example.atlassian.net/secure/useravatar?ownerId=a"
        ));
        assert!(!on(
            &jira,
            "https://example.atlassian.net/rest/api/3/myself"
        ));
        assert!(!on(
            &jira,
            "https://avatar-management--avatars.evil.example/a/b/48"
        ));
    }

    #[test]
    fn only_the_forges_own_images_are_fetched() {
        let gh = |u: &str| split(u).is_some_and(|(h, p)| github_host(&h, p));
        assert!(gh(
            "https://private-user-images.githubusercontent.com/1/2-x.png?jwt=y"
        ));
        assert!(gh("https://github.com/user-attachments/assets/abc"));
        assert!(!gh("https://github.com/owner/repo/settings"));
        assert!(!gh("https://evil.example/x.png"));
        assert!(!gh("http://user-images.githubusercontent.com/x.png"));

        let server = Source {
            kind: Kind::GitHub,
            site: Some("https://GitHub.Example.com/".into()),
            ..Default::default()
        };
        let ghe = |u: &str| split(u).is_some_and(|(h, p)| enterprise_upload(&server, &h, p));
        assert!(ghe("https://github.example.com/storage/user/12/files/abc"));
        assert!(ghe(
            "https://github.example.com/user-attachments/assets/abc"
        ));
        assert!(!ghe("https://github.example.com/owner/repo/settings"));
        assert!(!ghe("https://evil.example/storage/user/1"));
        let cloud = Source {
            kind: Kind::GitHub,
            ..Default::default()
        };
        assert!(!enterprise_upload(&cloud, "github.com", "/storage/user/1"));
        assert!(!gh(
            "https://user@private-user-images.githubusercontent.com/x"
        ));

        let az = |u: &str| split(u).is_some_and(|(h, p)| azure_attachment(&h, p, Some("contoso")));
        let path = "_apis/git/repositories/r1/pullRequests/7/attachments/image.png";
        assert!(az(&format!("https://dev.azure.com/contoso/p1/{path}")));
        assert!(az(&format!("https://dev.azure.com/Contoso/p1/{path}")));
        assert!(az(&format!("https://contoso.visualstudio.com/p1/{path}")));
        // Another organisation is somebody else's token.
        assert!(!az(&format!("https://dev.azure.com/fabrikam/p1/{path}")));
        assert!(!az(
            "https://dev.azure.com/contoso/p1/_apis/git/repositories/r1/items?path=x"
        ));
        assert!(!az(&format!(
            "https://dev.azure.com.evil.example/contoso/p1/{path}"
        )));
    }
}
