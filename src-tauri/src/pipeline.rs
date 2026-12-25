//! Orchestrateur asynchrone d'identification à 2 files (Issue #42) :
//!
//! - **File Tier 1 (Rapide)** : haute concurrence contrôlée (`TIER1_LOOKUP_CONCURRENCY`)
//!   traitant le cache local + les sources rapides (`Apple Music` → `Deezer`).
//!   Toute piste résolue est immédiatement transmise à l'UI sans attendre derrière une piste lente.
//! - **File Tier 2 (Lente / Fallback)** : parallélisme strictement borné (`TIER2_LOOKUP_CONCURRENCY`)
//!   recevant uniquement les pistes protégées (`Live`, `Remix`…) ou non résolues/ambiguës en Tier 1
//!   (`MusicBrainz` ≤ 1 req/s, `Discogs`, `yt-dlp`).
//! - **Cadencement IPC** : regroupe et fusionne les événements `PipelineProgressEvent`
//!   par fenêtre de temps (`PROGRESS_BATCH_FLUSH_MS`) ou taille (`PROGRESS_BATCH_MAX_SIZE`)
//!   afin de ne jamais saturer le pont IPC Tauri sur des lots de 20 000+ pistes.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use tokio::sync::{Mutex as AsyncMutex, mpsc};

use crate::api::{Tier1Outcome, Tier2PendingLookup};
use crate::models::{
    BatchSummary, BatchTrackInput, LookupStatus, MetadataLookupResult, PipelineProgressEvent,
    TrackStatus,
};

/// Concurrence contrôlée pour la file Tier 1 rapide (cache local + Apple Music → Deezer).
pub const TIER1_LOOKUP_CONCURRENCY: usize = 4;

/// Concurrence strictement bornée pour la file Tier 2 lente (`MusicBrainz`, `Discogs`, `yt-dlp`).
pub const TIER2_LOOKUP_CONCURRENCY: usize = 2;

/// Nombre maximal d'événements agrégés avant un flush IPC immédiat.
pub const PROGRESS_BATCH_MAX_SIZE: usize = 16;

/// Fenêtre maximale (en ms) avant le flush IPC d'un lot d'événements en attente.
pub const PROGRESS_BATCH_FLUSH_MS: u64 = 60;

#[derive(Debug, Clone, Copy)]
pub struct TwoTierLookupConfig {
    pub tier1_concurrency: usize,
    pub tier2_concurrency: usize,
    pub network_failure_threshold: usize,
    pub batch_max_size: usize,
    pub batch_flush_ms: u64,
}

impl Default for TwoTierLookupConfig {
    fn default() -> Self {
        Self {
            tier1_concurrency: TIER1_LOOKUP_CONCURRENCY,
            tier2_concurrency: TIER2_LOOKUP_CONCURRENCY,
            network_failure_threshold: 2,
            batch_max_size: PROGRESS_BATCH_MAX_SIZE,
            batch_flush_ms: PROGRESS_BATCH_FLUSH_MS,
        }
    }
}

#[derive(Default)]
struct TwoTierSharedState {
    finished_count: usize,
    completed_count: usize,
    needs_review_count: usize,
    failed_count: usize,
    consecutive_network_errors: usize,
    interrupted_by_network: bool,
    network_error_message: Option<String>,
}

struct Tier2Job {
    track_id: String,
    current_file_name: String,
    pending: Tier2PendingLookup,
}

/// Fusionne un lot d'événements de progression en conservant l'état le plus récent par `track_id`
/// (évite d'envoyer `Processing` + `Completed` redondants dans une même fenêtre IPC).
pub fn coalesce_progress_batch(events: Vec<PipelineProgressEvent>) -> Vec<PipelineProgressEvent> {
    if events.len() <= 1 {
        return events;
    }

    let mut latest_index_by_track: HashMap<String, usize> = HashMap::with_capacity(events.len());
    for (idx, ev) in events.iter().enumerate() {
        latest_index_by_track.insert(ev.track_id.clone(), idx);
    }

    events
        .into_iter()
        .enumerate()
        .filter(|(idx, ev)| latest_index_by_track.get(&ev.track_id) == Some(idx))
        .map(|(_, ev)| ev)
        .collect()
}

struct ProgressBatchEmitter {
    tx: Option<mpsc::UnboundedSender<PipelineProgressEvent>>,
    handle: tokio::task::JoinHandle<()>,
}

impl ProgressBatchEmitter {
    fn spawn<F>(max_size: usize, flush_ms: u64, mut emit_batch: F) -> Self
    where
        F: FnMut(Vec<PipelineProgressEvent>) + Send + 'static,
    {
        let (tx, mut rx) = mpsc::unbounded_channel::<PipelineProgressEvent>();
        let max_size = max_size.max(1);
        let flush_duration = Duration::from_millis(flush_ms.max(1));

        let handle = tokio::spawn(async move {
            let mut buffer: Vec<PipelineProgressEvent> = Vec::with_capacity(max_size);

            loop {
                if buffer.is_empty() {
                    match rx.recv().await {
                        Some(ev) => {
                            buffer.push(ev);
                            if buffer.len() >= max_size {
                                let batch = coalesce_progress_batch(std::mem::take(&mut buffer));
                                if !batch.is_empty() {
                                    emit_batch(batch);
                                }
                            }
                        }
                        None => break,
                    }
                } else {
                    let sleep = tokio::time::sleep(flush_duration);
                    tokio::pin!(sleep);

                    tokio::select! {
                        biased;
                        maybe_ev = rx.recv() => {
                            match maybe_ev {
                                Some(ev) => {
                                    buffer.push(ev);
                                    if buffer.len() >= max_size {
                                        let batch = coalesce_progress_batch(std::mem::take(&mut buffer));
                                        if !batch.is_empty() {
                                            emit_batch(batch);
                                        }
                                    }
                                }
                                None => {
                                    let batch = coalesce_progress_batch(std::mem::take(&mut buffer));
                                    if !batch.is_empty() {
                                        emit_batch(batch);
                                    }
                                    break;
                                }
                            }
                        }
                        _ = &mut sleep => {
                            let batch = coalesce_progress_batch(std::mem::take(&mut buffer));
                            if !batch.is_empty() {
                                emit_batch(batch);
                            }
                        }
                    }
                }
            }
        });

        Self {
            tx: Some(tx),
            handle,
        }
    }

    fn sender(&self) -> Option<mpsc::UnboundedSender<PipelineProgressEvent>> {
        self.tx.clone()
    }

    async fn finish(mut self) {
        drop(self.tx.take());
        let _ = self.handle.await;
    }
}

fn extract_file_name(source_path: &str) -> String {
    PathBuf::from(source_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| source_path.to_string())
}

async fn emit_lookup_result(
    state: &AsyncMutex<TwoTierSharedState>,
    progress_tx: &Option<mpsc::UnboundedSender<PipelineProgressEvent>>,
    total: usize,
    track_id: String,
    current_file_name: String,
    lookup: MetadataLookupResult,
) {
    if lookup.status == LookupStatus::Matched && lookup.metadata.is_some() {
        let (done_index, done_percent) = {
            let mut st = state.lock().await;
            st.consecutive_network_errors = 0;
            st.finished_count += 1;
            st.completed_count += 1;
            let idx = st.finished_count;
            let pct = ((idx * 100) / total.max(1)) as u8;
            (idx, pct)
        };
        if let Some(tx) = progress_tx {
            let _ = tx.send(PipelineProgressEvent {
                track_id,
                current_index: done_index,
                total_tracks: total,
                percent: done_percent,
                current_file_name,
                track_status: TrackStatus::Completed,
                metadata: lookup.metadata,
                exported_path: None,
                review_reason: None,
                query_used: Some(lookup.query_used),
                candidates: Vec::new(),
            });
        }
    } else {
        let (done_index, done_percent) = {
            let mut st = state.lock().await;
            st.consecutive_network_errors = 0;
            st.finished_count += 1;
            st.needs_review_count += 1;
            let idx = st.finished_count;
            let pct = ((idx * 100) / total.max(1)) as u8;
            (idx, pct)
        };
        if let Some(tx) = progress_tx {
            let _ = tx.send(PipelineProgressEvent {
                track_id,
                current_index: done_index,
                total_tracks: total,
                percent: done_percent,
                current_file_name,
                track_status: TrackStatus::NeedsReview,
                metadata: None,
                exported_path: None,
                review_reason: lookup.reason,
                query_used: Some(lookup.query_used),
                candidates: lookup.candidates,
            });
        }
    }
}

/// Exécute l'identification par lots en 2 files parallèles indépendantes :
/// - **Tier 1 (rapide)** : cache local + `tier1_fn` (`Apple Music` → `Deezer`).
/// - **Tier 2 (lente)** : `tier2_fn` (`MusicBrainz`, `Discogs`, `yt-dlp`) sur les seules pistes escaladées.
pub async fn execute_two_tier_lookup<T1Fn, T1Fut, T2Fn, T2Fut, NetFn, EmitFn>(
    tracks: Vec<BatchTrackInput>,
    config: TwoTierLookupConfig,
    stop_flag: Arc<AtomicBool>,
    tier1_fn: T1Fn,
    tier2_fn: T2Fn,
    is_network_err_fn: NetFn,
    emit_batch_fn: EmitFn,
) -> BatchSummary
where
    T1Fn: Fn(BatchTrackInput) -> T1Fut + Send + Sync + 'static,
    T1Fut: Future<Output = Result<Tier1Outcome, String>> + Send + 'static,
    T2Fn: Fn(Tier2PendingLookup) -> T2Fut + Send + Sync + 'static,
    T2Fut: Future<Output = MetadataLookupResult> + Send + 'static,
    NetFn: Fn(&str) -> bool + Send + Sync + 'static,
    EmitFn: FnMut(Vec<PipelineProgressEvent>) + Send + 'static,
{
    let total = tracks.len();
    if total == 0 {
        return BatchSummary {
            total: 0,
            completed_count: 0,
            needs_review_count: 0,
            failed_count: 0,
            export_directory: String::new(),
            interrupted_by_network: false,
            network_error_message: None,
            remaining_count: 0,
            last_exported_path: None,
        };
    }

    let tier1_workers = config.tier1_concurrency.max(1).min(total);
    let tier2_workers = config.tier2_concurrency.max(1).min(total);
    let failure_threshold = config.network_failure_threshold.max(1);

    let queue = Arc::new(AsyncMutex::new(VecDeque::from(tracks)));
    let state = Arc::new(AsyncMutex::new(TwoTierSharedState::default()));
    let tier1_fn = Arc::new(tier1_fn);
    let tier2_fn = Arc::new(tier2_fn);
    let is_network_err_fn = Arc::new(is_network_err_fn);

    let emitter = ProgressBatchEmitter::spawn(
        config.batch_max_size,
        config.batch_flush_ms,
        emit_batch_fn,
    );
    let (tier2_tx, tier2_rx) = mpsc::unbounded_channel::<Tier2Job>();
    let tier2_rx = Arc::new(AsyncMutex::new(tier2_rx));

    // Spawn Tier 1 (fast) workers
    let mut tier1_handles = Vec::with_capacity(tier1_workers);
    for _ in 0..tier1_workers {
        let queue = Arc::clone(&queue);
        let state = Arc::clone(&state);
        let stop_flag = Arc::clone(&stop_flag);
        let tier1_fn = Arc::clone(&tier1_fn);
        let is_network_err_fn = Arc::clone(&is_network_err_fn);
        let tier2_tx = tier2_tx.clone();
        let progress_tx = emitter.sender();

        tier1_handles.push(tokio::spawn(async move {
            loop {
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }

                let item = {
                    let mut q = queue.lock().await;
                    q.pop_front()
                };
                let Some(item) = item else {
                    break;
                };

                let current_file_name = extract_file_name(&item.source_path);

                // Cache local déjà résolu -> complétion immédiate sans appel réseau ni Tier 2.
                if let Some(cached_meta) = item.cached_metadata.clone() {
                    let (done_index, done_percent) = {
                        let mut st = state.lock().await;
                        st.consecutive_network_errors = 0;
                        st.finished_count += 1;
                        st.completed_count += 1;
                        let idx = st.finished_count;
                        let pct = ((idx * 100) / total.max(1)) as u8;
                        (idx, pct)
                    };
                    if let Some(tx) = &progress_tx {
                        let _ = tx.send(PipelineProgressEvent {
                            track_id: item.id,
                            current_index: done_index,
                            total_tracks: total,
                            percent: done_percent,
                            current_file_name,
                            track_status: TrackStatus::Completed,
                            metadata: Some(cached_meta),
                            exported_path: None,
                            review_reason: None,
                            query_used: None,
                            candidates: Vec::new(),
                        });
                    }
                    continue;
                }

                let (start_index, start_percent) = {
                    let st = state.lock().await;
                    let idx = (st.finished_count + 1).min(total);
                    let pct = ((st.finished_count * 100) / total.max(1)) as u8;
                    (idx, pct)
                };

                if let Some(tx) = &progress_tx {
                    let _ = tx.send(PipelineProgressEvent {
                        track_id: item.id.clone(),
                        current_index: start_index,
                        total_tracks: total,
                        percent: start_percent,
                        current_file_name: current_file_name.clone(),
                        track_status: TrackStatus::Processing,
                        metadata: None,
                        exported_path: None,
                        review_reason: None,
                        query_used: None,
                        candidates: Vec::new(),
                    });
                }

                let track_id = item.id.clone();
                match (tier1_fn)(item).await {
                    Ok(Tier1Outcome::Resolved(lookup)) => {
                        emit_lookup_result(
                            &state,
                            &progress_tx,
                            total,
                            track_id,
                            current_file_name,
                            *lookup,
                        )
                        .await;
                    }
                    Ok(Tier1Outcome::EscalateToTier2(pending)) => {
                        // Réinitialise le compteur d'erreurs réseau consécutives sur réponse Tier 1 valide.
                        {
                            let mut st = state.lock().await;
                            st.consecutive_network_errors = 0;
                        }
                        if tier2_tx
                            .send(Tier2Job {
                                track_id,
                                current_file_name,
                                pending: *pending,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(err) => {
                        let is_net_err = (is_network_err_fn)(&err);
                        let (done_index, done_percent, should_stop) = {
                            let mut st = state.lock().await;
                            st.finished_count += 1;
                            st.failed_count += 1;
                            let idx = st.finished_count;
                            let pct = ((idx * 100) / total.max(1)) as u8;
                            let mut trip = false;
                            if is_net_err {
                                st.consecutive_network_errors += 1;
                                if st.consecutive_network_errors >= failure_threshold
                                    || idx == total
                                {
                                    st.interrupted_by_network = true;
                                    st.network_error_message = Some(err.clone());
                                    trip = true;
                                }
                            } else {
                                st.consecutive_network_errors = 0;
                            }
                            (idx, pct, trip)
                        };
                        if let Some(tx) = &progress_tx {
                            let _ = tx.send(PipelineProgressEvent {
                                track_id,
                                current_index: done_index,
                                total_tracks: total,
                                percent: done_percent,
                                current_file_name,
                                track_status: TrackStatus::Failed,
                                metadata: None,
                                exported_path: None,
                                review_reason: Some(err),
                                query_used: None,
                                candidates: Vec::new(),
                            });
                        }
                        if should_stop {
                            stop_flag.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                }
            }
        }));
    }

    // Indispensable : libère l'émetteur parent pour fermer le canal Tier 2 dès que Tier 1 termine.
    drop(tier2_tx);

    // Spawn Tier 2 (slow / fallback) workers
    let mut tier2_handles = Vec::with_capacity(tier2_workers);
    for _ in 0..tier2_workers {
        let tier2_rx = Arc::clone(&tier2_rx);
        let state = Arc::clone(&state);
        let stop_flag = Arc::clone(&stop_flag);
        let tier2_fn = Arc::clone(&tier2_fn);
        let progress_tx = emitter.sender();

        tier2_handles.push(tokio::spawn(async move {
            loop {
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }

                let job = {
                    let mut rx = tier2_rx.lock().await;
                    rx.recv().await
                };
                let Some(job) = job else {
                    break;
                };

                if stop_flag.load(Ordering::SeqCst) {
                    // Interrompu juste avant de démarrer ce job Tier 2 : on ne lance pas d'appel lent.
                    break;
                }

                let lookup = (tier2_fn)(job.pending).await;
                emit_lookup_result(
                    &state,
                    &progress_tx,
                    total,
                    job.track_id,
                    job.current_file_name,
                    lookup,
                )
                .await;
            }
        }));
    }

    for handle in tier1_handles {
        let _ = handle.await;
    }
    for handle in tier2_handles {
        let _ = handle.await;
    }

    // Flush final garanti avant le retour de la commande Tauri.
    emitter.finish().await;

    let unstarted_tier1 = queue.lock().await.len();
    let mut unstarted_tier2 = 0usize;
    {
        let mut rx = tier2_rx.lock().await;
        while rx.try_recv().is_ok() {
            unstarted_tier2 += 1;
        }
    }

    let st = state.lock().await;
    let accounted_unfinished = total.saturating_sub(st.finished_count);
    let unstarted_total = accounted_unfinished.max(unstarted_tier1 + unstarted_tier2);
    let remaining_count = if st.interrupted_by_network {
        unstarted_total + st.consecutive_network_errors
    } else if stop_flag.load(Ordering::SeqCst) {
        unstarted_total
    } else {
        0
    };

    BatchSummary {
        total,
        completed_count: st.completed_count,
        needs_review_count: st.needs_review_count,
        failed_count: st.failed_count,
        export_directory: String::new(),
        interrupted_by_network: st.interrupted_by_network,
        network_error_message: st.network_error_message.clone(),
        remaining_count,
        last_exported_path: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MetadataSource, TrackMetadata};
    use std::sync::atomic::AtomicUsize;

    fn sample_meta(title: &str) -> TrackMetadata {
        TrackMetadata {
            title: title.to_string(),
            artist: "Daft Punk".to_string(),
            album_artist: "Daft Punk".to_string(),
            album: "Discovery".to_string(),
            track_number: Some(1),
            track_total: Some(14),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2001),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(123),
            initial_key: None,
        }
    }

    fn make_track(id: &str, cached: bool) -> BatchTrackInput {
        BatchTrackInput {
            id: id.to_string(),
            source_path: format!("/music/{id}.mp3"),
            cached_metadata: if cached { Some(sample_meta(id)) } else { None },
            local_artwork_path: None,
            duration_secs: None,
        }
    }

    #[tokio::test]
    async fn routes_fast_tier1_without_blocking_on_slow_tier2_and_loses_zero_tracks() {
        // 30 pistes : 10 lentes (Tier 2) placées EN PREMIER, suivies de 20 rapides (Tier 1).
        // Les pistes rapides doivent se terminer avant la fin des pistes lentes Tier 2.
        let mut tracks = Vec::new();
        for i in 0..10 {
            tracks.push(make_track(&format!("slow_{i}"), false));
        }
        for i in 0..20 {
            tracks.push(make_track(&format!("fast_{i}"), false));
        }

        let completion_order = Arc::new(AsyncMutex::new(Vec::<String>::new()));
        let completion_order_emit = Arc::clone(&completion_order);

        let summary = execute_two_tier_lookup(
            tracks,
            TwoTierLookupConfig {
                tier1_concurrency: 4,
                tier2_concurrency: 2,
                network_failure_threshold: 2,
                batch_max_size: 4,
                batch_flush_ms: 10,
            },
            Arc::new(AtomicBool::new(false)),
            |item| async move {
                if item.id.starts_with("slow_") {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                    Ok(Tier1Outcome::EscalateToTier2(Box::new(Tier2PendingLookup {
                        lookup: MetadataLookupResult {
                            status: LookupStatus::ProtectedVersion,
                            query_used: item.id.clone(),
                            storefront: None,
                            metadata: None,
                            candidates: Vec::new(),
                            reason: Some("Protégé".to_string()),
                            detected_keyword: Some("remix".to_string()),
                        },
                        found_sources: Vec::new(),
                        escalation: None,
                    })))
                } else {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                    Ok(Tier1Outcome::Resolved(Box::new(MetadataLookupResult {
                        status: LookupStatus::Matched,
                        query_used: item.id.clone(),
                        storefront: Some("US".to_string()),
                        metadata: Some(sample_meta(&item.id)),
                        candidates: Vec::new(),
                        reason: None,
                        detected_keyword: None,
                    })))
                }
            },
            |pending| async move {
                tokio::time::sleep(Duration::from_millis(45)).await;
                let mut res = pending.lookup;
                res.reason = Some("Tier 2 traité".to_string());
                res
            },
            |_| false,
            move |batch| {
                let order = Arc::clone(&completion_order_emit);
                tokio::spawn(async move {
                    let mut guard = order.lock().await;
                    for ev in batch {
                        if ev.track_status != TrackStatus::Processing {
                            guard.push(ev.track_id);
                        }
                    }
                });
            },
        )
        .await;

        tokio::time::sleep(Duration::from_millis(25)).await;

        assert_eq!(summary.total, 30);
        assert_eq!(summary.completed_count, 20);
        assert_eq!(summary.needs_review_count, 10);
        assert_eq!(summary.failed_count, 0);
        assert_eq!(summary.remaining_count, 0);
        assert!(!summary.interrupted_by_network);

        let order = completion_order.lock().await;
        assert_eq!(order.len(), 30);
        // Au moins une grande majorité des pistes rapides doivent avoir terminé avant la dernière lente.
        let first_fast_pos = order
            .iter()
            .position(|id| id.starts_with("fast_"))
            .expect("fast track present");
        let last_slow_pos = order
            .iter()
            .rposition(|id| id.starts_with("slow_"))
            .expect("slow track present");
        assert!(
            first_fast_pos < last_slow_pos,
            "Tier 1 fast tracks must complete before slow Tier 2 finishes: order={order:?}"
        );
    }

    #[tokio::test]
    async fn enforces_independent_tier1_and_tier2_concurrency_bounds() {
        let mut tracks = Vec::new();
        for i in 0..24 {
            tracks.push(make_track(&format!("track_{i}"), false));
        }

        let active_t1 = Arc::new(AtomicUsize::new(0));
        let peak_t1 = Arc::new(AtomicUsize::new(0));
        let active_t2 = Arc::new(AtomicUsize::new(0));
        let peak_t2 = Arc::new(AtomicUsize::new(0));

        let active_t1_c = Arc::clone(&active_t1);
        let peak_t1_c = Arc::clone(&peak_t1);
        let active_t2_c = Arc::clone(&active_t2);
        let peak_t2_c = Arc::clone(&peak_t2);

        let summary = execute_two_tier_lookup(
            tracks,
            TwoTierLookupConfig {
                tier1_concurrency: 4,
                tier2_concurrency: 2,
                network_failure_threshold: 2,
                batch_max_size: 8,
                batch_flush_ms: 15,
            },
            Arc::new(AtomicBool::new(false)),
            move |item| {
                let active = Arc::clone(&active_t1_c);
                let peak = Arc::clone(&peak_t1_c);
                async move {
                    let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(cur, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    active.fetch_sub(1, Ordering::SeqCst);

                    if item.id.ends_with('0')
                        || item.id.ends_with('2')
                        || item.id.ends_with('4')
                        || item.id.ends_with('6')
                    {
                        Ok(Tier1Outcome::EscalateToTier2(Box::new(Tier2PendingLookup {
                            lookup: MetadataLookupResult {
                                status: LookupStatus::NotFound,
                                query_used: item.id,
                                storefront: None,
                                metadata: None,
                                candidates: Vec::new(),
                                reason: None,
                                detected_keyword: None,
                            },
                            found_sources: Vec::new(),
                            escalation: None,
                        })))
                    } else {
                        Ok(Tier1Outcome::Resolved(Box::new(MetadataLookupResult {
                            status: LookupStatus::Matched,
                            query_used: item.id.clone(),
                            storefront: Some("US".to_string()),
                            metadata: Some(sample_meta(&item.id)),
                            candidates: Vec::new(),
                            reason: None,
                            detected_keyword: None,
                        })))
                    }
                }
            },
            move |pending| {
                let active = Arc::clone(&active_t2_c);
                let peak = Arc::clone(&peak_t2_c);
                async move {
                    let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(cur, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(15)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    pending.lookup
                }
            },
            |_| false,
            |_| {},
        )
        .await;

        assert_eq!(summary.total, 24);
        assert_eq!(summary.completed_count + summary.needs_review_count, 24);
        assert!(peak_t1.load(Ordering::SeqCst) <= 4);
        assert!(peak_t1.load(Ordering::SeqCst) >= 2);
        assert!(peak_t2.load(Ordering::SeqCst) <= 2);
        assert!(peak_t2.load(Ordering::SeqCst) >= 1);
    }

    #[tokio::test]
    async fn resolves_cached_metadata_immediately_without_network_calls() {
        let tracks = vec![
            make_track("cached_1", true),
            make_track("cached_2", true),
            make_track("cached_3", true),
        ];
        let tier1_calls = Arc::new(AtomicUsize::new(0));
        let tier2_calls = Arc::new(AtomicUsize::new(0));
        let t1 = Arc::clone(&tier1_calls);
        let t2 = Arc::clone(&tier2_calls);

        let summary = execute_two_tier_lookup(
            tracks,
            TwoTierLookupConfig::default(),
            Arc::new(AtomicBool::new(false)),
            move |_| {
                t1.fetch_add(1, Ordering::SeqCst);
                async { Err("should not be called".to_string()) }
            },
            move |pending| {
                t2.fetch_add(1, Ordering::SeqCst);
                async move { pending.lookup }
            },
            |_| false,
            |_| {},
        )
        .await;

        assert_eq!(summary.completed_count, 3);
        assert_eq!(tier1_calls.load(Ordering::SeqCst), 0);
        assert_eq!(tier2_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn stops_cleanly_on_network_interruption_without_deadlock() {
        let tracks: Vec<BatchTrackInput> = (0..12)
            .map(|i| make_track(&format!("net_{i}"), false))
            .collect();

        let summary = execute_two_tier_lookup(
            tracks,
            TwoTierLookupConfig {
                tier1_concurrency: 2,
                tier2_concurrency: 2,
                network_failure_threshold: 2,
                batch_max_size: 8,
                batch_flush_ms: 10,
            },
            Arc::new(AtomicBool::new(false)),
            |_| async {
                tokio::time::sleep(Duration::from_millis(5)).await;
                Err("Erreur réseau : connection reset by peer".to_string())
            },
            |pending| async move { pending.lookup },
            |err| err.contains("réseau"),
            |_| {},
        )
        .await;

        assert!(summary.interrupted_by_network);
        assert!(summary.failed_count >= 2);
        assert!(summary.remaining_count > 0);
        assert!(summary.completed_count == 0);
    }

    #[test]
    fn coalesces_progress_events_keeping_latest_state_per_track() {
        let ev = |id: &str, status: TrackStatus, idx: usize| PipelineProgressEvent {
            track_id: id.to_string(),
            current_index: idx,
            total_tracks: 10,
            percent: (idx * 10) as u8,
            current_file_name: format!("{id}.mp3"),
            track_status: status,
            metadata: None,
            exported_path: None,
            review_reason: None,
            query_used: None,
            candidates: Vec::new(),
        };

        let coalesced = coalesce_progress_batch(vec![
            ev("a", TrackStatus::Processing, 1),
            ev("b", TrackStatus::Processing, 1),
            ev("a", TrackStatus::Completed, 1),
            ev("c", TrackStatus::NeedsReview, 2),
            ev("b", TrackStatus::Completed, 3),
        ]);

        assert_eq!(coalesced.len(), 3);
        assert_eq!(coalesced[0].track_id, "a");
        assert_eq!(coalesced[0].track_status, TrackStatus::Completed);
        assert_eq!(coalesced[1].track_id, "c");
        assert_eq!(coalesced[1].track_status, TrackStatus::NeedsReview);
        assert_eq!(coalesced[2].track_id, "b");
        assert_eq!(coalesced[2].track_status, TrackStatus::Completed);
    }

    #[tokio::test]
    async fn cancels_cleanly_via_external_stop_flag_without_deadlock() {
        let tracks: Vec<BatchTrackInput> = (0..40)
            .map(|i| make_track(&format!("cancel_{i}"), false))
            .collect();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_trigger = Arc::clone(&stop_flag);
        let processed_t1 = Arc::new(AtomicUsize::new(0));
        let processed_t1_c = Arc::clone(&processed_t1);

        let summary = execute_two_tier_lookup(
            tracks,
            TwoTierLookupConfig {
                tier1_concurrency: 4,
                tier2_concurrency: 2,
                network_failure_threshold: 2,
                batch_max_size: 8,
                batch_flush_ms: 10,
            },
            stop_flag,
            move |item| {
                let stop = Arc::clone(&stop_for_trigger);
                let count = Arc::clone(&processed_t1_c);
                async move {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    if count.fetch_add(1, Ordering::SeqCst) >= 5 {
                        stop.store(true, Ordering::SeqCst);
                    }
                    Ok(Tier1Outcome::EscalateToTier2(Box::new(Tier2PendingLookup {
                        lookup: MetadataLookupResult {
                            status: LookupStatus::NotFound,
                            query_used: item.id,
                            storefront: None,
                            metadata: None,
                            candidates: Vec::new(),
                            reason: None,
                            detected_keyword: None,
                        },
                        found_sources: Vec::new(),
                        escalation: None,
                    })))
                }
            },
            |pending| async move {
                tokio::time::sleep(Duration::from_millis(10)).await;
                pending.lookup
            },
            |_| false,
            |_| {},
        )
        .await;

        assert_eq!(summary.total, 40);
        assert!(!summary.interrupted_by_network);
        assert!(summary.remaining_count > 0);
        assert_eq!(
            summary.completed_count
                + summary.needs_review_count
                + summary.failed_count
                + summary.remaining_count,
            40
        );
    }
}
