//! THROWAWAY probe; deleted before finishing.
use super::*;
use innertube_rs::parser::{NodeListExt, Parser};
use serde_json::{Value, json};

const SP: &str = "/private/tmp/claude-501/-Users-worf-Enterprise-engineering-Spotify-DL/153f4570-cd59-41db-ad8f-0978b877d252/scratchpad/probe";

fn gate(wanted: &Wanted<'_>, found: &Found) -> String {
    let Some(d) = found.duration else { return "no-dur".into() };
    let Some(w) = wanted.duration else { return "no-want".into() };
    let gap = d.abs_diff(w).as_secs_f64();
    let t = titles_match(&normalise(wanted.title), &normalise(&found.title));
    let fa: Vec<String> = found.artists.iter().map(|a| normalise(a)).collect();
    let a = wanted.artists.iter().any(|x| fa.iter().any(|h| close_match(&normalise(x), h).is_some()));
    format!("gap={gap} title={t} artist={a} pass={}", score(wanted, found).is_some())
}

#[tokio::test]
#[ignore = "probe"]
async fn probe() {
    let m = Matcher::new().await.unwrap_or_else(|e| panic!("{e}"));
    let sample: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(format!("{SP}/sample.json")).unwrap_or_default()).unwrap_or_default();
    let filter = innertube_rs::utils::proto::encode_music_search_filter(MusicSearchFilter::Songs).unwrap_or_default();
    let mut out = Vec::new();
    for s in &sample {
        let title = s["title"].as_str().unwrap_or_default().to_owned();
        let artists: Vec<String> = s["artists"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_owned)).collect();
        let album = s["album"].as_str().unwrap_or_default().to_owned();
        let isrc = s["isrc"].as_str().unwrap_or_default().to_owned();
        let wanted = Wanted { title: &title, artists: &artists, album: &album, duration: s["duration"].as_u64().map(Duration::from_secs) };
        let queries = [("isrc", isrc.clone()), ("text", format!("{} {}", artists.first().map_or("", String::as_str), title)), ("title", title.clone())];
        let mut qs = Vec::new();
        for (kind, q) in queries {
            tokio::time::sleep(Duration::from_millis(1300)).await;
            let resp = m.client.session.post_innertube_client("YTMUSIC", "/search", json!({"query": q, "params": filter})).await;
            let raw: Value = match resp { Ok(r) => r.json().await.unwrap_or_default(), Err(e) => { eprintln!("ERR {e}"); return; } };
            let tree = Parser::parse_tree(&raw);
            let mut items = Vec::new();
            for node in tree.find_music_items().into_iter().take(RESULTS_CHECKED) {
                let f = Found { video_id: node.id.clone().unwrap_or_default(), title: node.title.clone(), artists: node.artists.iter().map(|a| a.name.clone()).collect(), album: node.album.clone(), duration: node.duration_ms.map(Duration::from_millis) };
                items.push(json!({"id": f.video_id, "title": f.title, "artists": f.artists, "album": f.album, "ms": node.duration_ms, "subtitle": node.subtitle, "gate": gate(&wanted, &f)}));
            }
            eprintln!("{kind}: {} items for {q}", items.len());
            qs.push(json!({"kind": kind, "query": q, "items": items}));
        }
        out.push(json!({"song": s, "queries": qs}));
        std::fs::write(format!("{SP}/results.json"), serde_json::to_string_pretty(&out).unwrap_or_default()).unwrap_or_default();
    }
}
