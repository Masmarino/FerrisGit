use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::wiki::{NewWiki, Wiki, WikiStorePort};
use ferrisgit_domain::wiki_page::{WikiRevision, WikiWriterPort};
use uuid::Uuid;

use super::find_in;

pub struct FakeWikis {
    wikis: Mutex<Vec<Wiki>>,
}

impl FakeWikis {
    pub fn new(wikis: Vec<Wiki>) -> Self {
        Self {
            wikis: Mutex::new(wikis),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, repository_id: Uuid) -> Option<Wiki> {
        find_in(&self.wikis, |w| w.repository_id == repository_id)
    }
}

#[async_trait]
impl WikiStorePort for FakeWikis {
    async fn find_by_repository_id(
        &self,
        repository_id: Uuid,
    ) -> Result<Option<Wiki>, DomainError> {
        Ok(find_in(&self.wikis, |w| w.repository_id == repository_id))
    }

    /// An existing row wins: `new_wiki.disk_path` only counts the first time, like `ON CONFLICT`.
    async fn find_or_create(&self, new_wiki: NewWiki) -> Result<Wiki, DomainError> {
        let mut wikis = self.wikis.lock().unwrap();
        if let Some(existing) = wikis
            .iter()
            .find(|w| w.repository_id == new_wiki.repository_id)
        {
            return Ok(existing.clone());
        }
        let wiki = Wiki {
            id: Uuid::new_v4(),
            repository_id: new_wiki.repository_id,
            disk_path: new_wiki.disk_path,
            created_at: Utc::now(),
        };
        wikis.push(wiki.clone());
        Ok(wiki)
    }
}

/// Tracks a head sha and the pages per `wiki_disk_path`, with the same compare-and-swap as `GitWikiWriter`: `base_sha`
/// must equal the head (`None` only for the first commit), else `Conflict`.
#[derive(Default)]
pub struct FakeWikiWriter {
    ensure_calls: Mutex<Vec<String>>,
    save_calls: Mutex<Vec<(String, String, Option<String>)>>,
    delete_calls: Mutex<Vec<(String, String, String)>>,
    heads: Mutex<HashMap<String, String>>,
    pages: Mutex<HashMap<(String, String), String>>,
    next_sha: Mutex<u64>,
}

impl FakeWikiWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ensure_calls(&self) -> Vec<String> {
        self.ensure_calls.lock().unwrap().clone()
    }

    pub fn save_calls(&self) -> Vec<(String, String, Option<String>)> {
        self.save_calls.lock().unwrap().clone()
    }

    pub fn delete_calls(&self) -> Vec<(String, String, String)> {
        self.delete_calls.lock().unwrap().clone()
    }

    pub fn page_content_of(&self, wiki_disk_path: &str, slug: &str) -> Option<String> {
        self.pages
            .lock()
            .unwrap()
            .get(&(wiki_disk_path.to_string(), slug.to_string()))
            .cloned()
    }

    /// A unique 40-hex sha per write, so writes never collide on a `base_sha`.
    fn fresh_sha(&self) -> String {
        let mut next = self.next_sha.lock().unwrap();
        *next += 1;
        format!("{:040x}", *next)
    }
}

#[async_trait]
impl WikiWriterPort for FakeWikiWriter {
    async fn ensure_wiki_repo_exists(&self, wiki_disk_path: &str) -> Result<(), DomainError> {
        self.ensure_calls
            .lock()
            .unwrap()
            .push(wiki_disk_path.to_string());
        Ok(())
    }

    /// Compare-and-swap on the in-memory head like `GitWikiWriter::save_page`: `Conflict` unless `base_sha` is the current
    /// head (`None` for a wiki with no commits).
    async fn save_page(
        &self,
        wiki_disk_path: &str,
        slug: &str,
        content: &str,
        base_sha: Option<&str>,
        author_name: &str,
        author_email: &str,
        message: &str,
    ) -> Result<WikiRevision, DomainError> {
        self.save_calls.lock().unwrap().push((
            wiki_disk_path.to_string(),
            slug.to_string(),
            base_sha.map(str::to_string),
        ));
        let mut heads = self.heads.lock().unwrap();
        if heads.get(wiki_disk_path).map(String::as_str) != base_sha {
            return Err(DomainError::Conflict(
                "the wiki changed since you loaded this page".to_string(),
            ));
        }
        let new_sha = self.fresh_sha();
        heads.insert(wiki_disk_path.to_string(), new_sha.clone());
        drop(heads);
        self.pages.lock().unwrap().insert(
            (wiki_disk_path.to_string(), slug.to_string()),
            content.to_string(),
        );
        Ok(WikiRevision {
            commit_sha: new_sha,
            author_name: author_name.to_string(),
            author_email: author_email.to_string(),
            committed_at: Utc::now(),
            message: message.to_string(),
        })
    }

    /// Same compare-and-swap as `save_page`, plus `NotFound` when the page isn't stored.
    async fn delete_page(
        &self,
        wiki_disk_path: &str,
        slug: &str,
        base_sha: &str,
        _author_name: &str,
        _author_email: &str,
        _message: &str,
    ) -> Result<(), DomainError> {
        self.delete_calls.lock().unwrap().push((
            wiki_disk_path.to_string(),
            slug.to_string(),
            base_sha.to_string(),
        ));
        let mut heads = self.heads.lock().unwrap();
        if heads.get(wiki_disk_path).map(String::as_str) != Some(base_sha) {
            return Err(DomainError::Conflict(
                "the wiki changed since you loaded this page".to_string(),
            ));
        }
        let mut pages = self.pages.lock().unwrap();
        if pages
            .remove(&(wiki_disk_path.to_string(), slug.to_string()))
            .is_none()
        {
            return Err(DomainError::NotFound(format!("wiki page '{slug}'")));
        }
        drop(pages);
        let new_sha = self.fresh_sha();
        heads.insert(wiki_disk_path.to_string(), new_sha);
        Ok(())
    }

    async fn heal_dangling_head(&self, _wiki_disk_path: &str) -> Result<(), DomainError> {
        Ok(())
    }
}
