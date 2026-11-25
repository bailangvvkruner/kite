//! `GET /api/v1/contents/{id}/media`, the files an item keeps beside it.
//!
//! A read, and the first one that looks at the content directory rather than at
//! the index. The studio asks for it as soon as an item is open, so it is the
//! third thing a page of the editor waits on; what it answers is a list of
//! files with the two addresses an author needs -- where the bytes live, and
//! what belongs in the markdown.

use axum::response::Response;

use kite_site::bundle;
use kite_site::paths;

use crate::api;
use crate::contents::{self, State};
use crate::wire;

/// The files an item keeps, as a build would publish them.
pub async fn list(state: &State, id: &str) -> Response {
    let row = match contents::row_of(state, id).await {
        Ok(row) => row,
        Err(refusal) => return *refusal,
    };
    let project = state.project().await;

    let mut out = wire::MediaList {
        bundle: false,
        items: Vec::new(),
    };
    // A kind the project no longer declares keeps nothing: the item is still in
    // the index, and its files are still on disk, but nothing says where they
    // are meant to be published, so nothing is claimed about them.
    let Some(kind) = project.kinds.iter().find(|kind| kind.kind == row.kind) else {
        return answer(out);
    };
    let Some(dir) = paths::media_dir(kind, &row.locator) else {
        return answer(out);
    };
    out.bundle = true;
    let files = match bundle::files(&project.root, &dir) {
        Ok(files) => files,
        Err(err) => return contents::internal(err.into()),
    };

    let page = project.resolver.for_item(&row.kind, &row.slug, &row.locale);
    for file in files {
        let name = file.name;
        out.items.push(wire::Media {
            url: join(&page, &name),
            media_type: bundle::type_of(&name),
            path: file.path,
            link: name.clone(),
            name,
            size: file.size,
        });
    }
    answer(out)
}

fn answer(list: wire::MediaList) -> Response {
    match api::succeed(&list) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// A URL with a file's name on the end of it.
///
/// The Go side uses `path.Join`, which cleans what it is given; so does this,
/// as far as a name can need it: a name comes from a walk of a directory, so it
/// holds no empty segment and no `.` or `..`, but the cleaning is here rather
/// than assumed away, because a URL is not the place to find out otherwise.
fn join(base: &str, name: &str) -> String {
    let rooted = base.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(name.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    match (rooted, parts.is_empty()) {
        (_, true) => ".".to_owned(),
        (true, false) => format!("/{}", parts.join("/")),
        (false, false) => parts.join("/"),
    }
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn a_link_is_the_page_and_the_files_name() {
        assert_eq!(join("/posts/one/", "a.png"), "/posts/one/a.png");
        assert_eq!(
            join("/posts/one/", "nested/b.pdf"),
            "/posts/one/nested/b.pdf"
        );
        assert_eq!(join("/blog/posts/one/", "a.png"), "/blog/posts/one/a.png");
        assert_eq!(join("/", "a.png"), "/a.png");
        assert_eq!(join("/posts/one", "a.png"), "/posts/one/a.png");
        // What Go's path.Join cleans, and so does this.
        assert_eq!(join("/posts//one/", "./a.png"), "/posts/one/a.png");
    }
}
