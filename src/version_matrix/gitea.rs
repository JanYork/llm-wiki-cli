use super::{Observation, invalid, oid};
use crate::error::Result;
use reqwest::{Client, Url};
use serde::Deserialize;
use std::time::Duration;

pub(super) struct Gitea {
    base: Url,
    client: Client,
    token: Option<String>,
    authenticated: bool,
    runtime: tokio::runtime::Runtime,
}

impl Gitea {
    pub(super) fn new(base: &str, authenticated: bool) -> Result<Self> {
        let base = Url::parse(base).map_err(|_| invalid("invalid Gitea base URL"))?;
        let loopback = matches!(base.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
        if !(base.scheme() == "https" || (!authenticated && loopback && base.scheme() == "http"))
            || base.host_str().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(invalid(
                "use an HTTPS Gitea base URL without credentials, query or fragment",
            ));
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let guard = runtime.enter();
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| invalid("cannot initialize Gitea reader"))?;
        drop(guard);
        Ok(Self {
            runtime,
            base,
            client,
            authenticated,
            token: if authenticated {
                std::env::var("LWC_GITEA_TOKEN")
                    .ok()
                    .filter(|s| !s.is_empty())
            } else {
                None
            },
        })
    }

    pub(super) fn branch(&self, slug: &str, name: &str) -> Observation {
        self.runtime.block_on(self.read_branch(slug, name))
    }

    async fn read_branch(&self, slug: &str, name: &str) -> Observation {
        if self.authenticated && self.token.is_none() {
            return Observation::Unknown("credential_unavailable");
        }
        let Some((owner, repo)) = slug.split_once('/') else {
            return Observation::Unknown("invalid_repository");
        };
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("HTTP URL")
            .pop_if_empty()
            .extend(["api", "v1", "repos", owner, repo, "branches", name]);
        let mut request = self.client.get(url);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let Ok(mut response) = request.send().await else {
            return Observation::Unknown("gitea_unreachable");
        };
        if !response.status().is_success() {
            // A concealed private repository can also return 404.
            return Observation::Unknown("gitea_branch_unavailable");
        }
        #[derive(Deserialize)]
        struct Branch {
            name: String,
            commit: Commit,
        }
        #[derive(Deserialize)]
        struct Commit {
            id: String,
        }
        let mut bytes = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() <= 128 * 1024 => {
                    bytes.extend_from_slice(&chunk)
                }
                Ok(None) => break,
                _ => return Observation::Unknown("invalid_gitea_response"),
            }
        }
        match serde_json::from_slice::<Branch>(&bytes) {
            Ok(b) if b.name == name && oid(&b.commit.id) => Observation::Found(b.commit.id),
            _ => Observation::Unknown("invalid_gitea_response"),
        }
    }
}
