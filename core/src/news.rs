//! Crypto news feed (RSS) for the AI.
//!
//! Pulls headlines from the three largest crypto news outlets and hands them to
//! Claude as extra context, so the AI can weigh breaking news alongside the
//! chart and indicators. Dependency-free: the RSS parser is plain string
//! scanning (titles only), which keeps the binary small and is unit-tested.

use crate::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// A news source: a display name and its RSS feed URL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewsSource {
    pub name: String,
    pub url: String,
}

/// The three largest English-language crypto outlets, by reach.
pub fn default_sources() -> Vec<NewsSource> {
    vec![
        NewsSource { name: "CoinDesk".into(), url: "https://www.coindesk.com/arc/outboundfeeds/rss/".into() },
        NewsSource { name: "Cointelegraph".into(), url: "https://cointelegraph.com/rss".into() },
        NewsSource { name: "Decrypt".into(), url: "https://decrypt.co/feed".into() },
    ]
}

/// A single headline.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NewsItem {
    pub source: String,
    pub title: String,
    pub published: Option<String>,
}

/// Fetches and parses RSS feeds.
pub struct NewsClient {
    http: reqwest::Client,
    sources: Vec<NewsSource>,
}

impl NewsClient {
    pub fn new(http: reqwest::Client, sources: Vec<NewsSource>) -> Self {
        Self { http, sources }
    }

    /// Fetch up to `per_source` latest headlines from each configured source.
    /// A failing source is skipped (its error is swallowed) so one dead feed
    /// never blocks the others.
    pub async fn headlines(&self, per_source: usize) -> Vec<NewsItem> {
        let mut out = Vec::new();
        for src in &self.sources {
            match self.fetch_one(src).await {
                Ok(mut items) => {
                    items.truncate(per_source);
                    out.extend(items);
                }
                Err(_) => continue,
            }
        }
        out
    }

    async fn fetch_one(&self, src: &NewsSource) -> Result<Vec<NewsItem>> {
        let xml = self
            .http
            .get(&src.url)
            .timeout(Duration::from_secs(12))
            .header("accept", "application/rss+xml, application/xml, text/xml")
            .send()
            .await?
            .error_for_status()
            .map_err(|e| crate::Error::Http(format!("news feed {} failed: {e}", src.name)))?
            .text()
            .await?;
        Ok(parse_rss(&xml, &src.name))
    }
}

/// Parse `<item>` titles (and optional `<pubDate>`) out of an RSS document.
/// Deliberately lenient and tag-soup tolerant: handles `<![CDATA[…]]>` and a
/// few common HTML entities, and ignores everything it doesn't understand.
pub fn parse_rss(xml: &str, source: &str) -> Vec<NewsItem> {
    let mut items = Vec::new();
    // Atom feeds use <entry>; RSS uses <item>. Support both.
    for (open, close) in [("<item", "</item>"), ("<entry", "</entry>")] {
        let mut rest = xml;
        while let Some(start) = rest.find(open) {
            let after = &rest[start..];
            let end = match after.find(close) {
                Some(e) => e + close.len(),
                None => break,
            };
            let block = &after[..end];
            if let Some(title) = extract_tag(block, "title") {
                let title = clean(&title);
                if !title.is_empty() {
                    let published = extract_tag(block, "pubDate")
                        .or_else(|| extract_tag(block, "published"))
                        .or_else(|| extract_tag(block, "updated"))
                        .map(|s| clean(&s));
                    items.push(NewsItem { source: source.to_string(), title, published });
                }
            }
            rest = &after[end..];
        }
        if !items.is_empty() {
            break; // matched the feed's element type
        }
    }
    items
}

/// Extract the inner text of the first `<tag ...>…</tag>` occurrence.
fn extract_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = block.find(&open)?;
    // Skip to the end of the opening tag ('>').
    let gt = block[start..].find('>')? + start + 1;
    let close = format!("</{tag}>");
    let end = block[gt..].find(&close)? + gt;
    Some(block[gt..end].to_string())
}

/// Strip CDATA wrappers, tags and decode a few common HTML entities.
fn clean(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if let Some(inner) = s.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")) {
        s = inner.to_string();
    }
    // Drop any stray tags.
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_items_with_cdata_and_entities() {
        let xml = r#"
        <rss><channel>
          <title>Feed</title>
          <item>
            <title><![CDATA[Bitcoin springt über 100k & mehr]]></title>
            <pubDate>Mon, 30 Nov 2026 10:00:00 GMT</pubDate>
          </item>
          <item>
            <title>Ethereum ETF approved &amp; live</title>
          </item>
        </channel></rss>"#;
        let items = parse_rss(xml, "CoinDesk");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].source, "CoinDesk");
        assert_eq!(items[0].title, "Bitcoin springt über 100k & mehr");
        assert_eq!(items[0].published.as_deref(), Some("Mon, 30 Nov 2026 10:00:00 GMT"));
        assert_eq!(items[1].title, "Ethereum ETF approved & live");
        assert_eq!(items[1].published, None);
    }

    #[test]
    fn parses_atom_entries() {
        let xml = r#"
        <feed xmlns="http://www.w3.org/2005/Atom">
          <entry><title>Solana hits new high</title><updated>2026-11-30T09:00:00Z</updated></entry>
        </feed>"#;
        let items = parse_rss(xml, "Decrypt");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Solana hits new high");
        assert_eq!(items[0].published.as_deref(), Some("2026-11-30T09:00:00Z"));
    }

    #[test]
    fn garbage_yields_no_items() {
        assert!(parse_rss("not xml at all", "X").is_empty());
        assert!(parse_rss("<rss><channel></channel></rss>", "X").is_empty());
    }

    #[test]
    fn default_sources_are_the_big_three() {
        let s = default_sources();
        assert_eq!(s.len(), 3);
        let names: Vec<&str> = s.iter().map(|x| x.name.as_str()).collect();
        assert!(names.contains(&"CoinDesk"));
        assert!(names.contains(&"Cointelegraph"));
        assert!(names.contains(&"Decrypt"));
    }
}
