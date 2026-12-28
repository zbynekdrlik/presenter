//! #555: two servers take the songs from each other through the real addresses.
//! What the exchange does with a hall that answers badly or not at all is tested
//! in `presenter-library`.
use presenter_api::library::slides::SlideTexts;
use presenter_core::PresentationId;
use presenter_library::{Edit, Pulled};

use super::two_halls::{find_song, make_song, pull, serve};
use crate::state::AppState;

async fn edit_first_slide(state: &AppState, id: PresentationId, text: &str) {
    let detail = state
        .songbook()
        .songs
        .read(id)
        .await
        .unwrap()
        .unwrap()
        .presentation;
    let texts = SlideTexts {
        main: text.to_string(),
        ..SlideTexts::default()
    };
    let slide = detail.slides[0].id;
    let edit = Edit::Write { slide, texts };
    state.edit_song(id, edit).await.unwrap();
}

#[tokio::test]
async fn create_propagates_a_to_b() {
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    make_song(&a, "Songs", "Amazing Grace").await;

    // B pulls from A.
    let Pulled { applied, .. } = pull(&b, &a_url).await;
    assert!(applied >= 1, "B must import the song created on A");

    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert!(
        find_song(&libs, "Amazing Grace").is_some(),
        "the song created on A appears on B"
    );
}

#[tokio::test]
async fn edit_and_rename_propagate() {
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let (_lib, id) = make_song(&a, "Songs", "Song").await;
    pull(&b, &a_url).await;

    // Rename + edit on A.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    a.songbook().songs.rename(id, "Renamed").await.unwrap();
    edit_first_slide(&a, id, "new text").await;

    pull(&b, &a_url).await;
    let libs = b.songbook().libraries.read_all().await.unwrap();
    let p = find_song(&libs, "Renamed").expect("renamed song synced to B");
    assert_eq!(p.slides[0].content.main.value(), "new text");
}

#[tokio::test]
async fn delete_to_trash_and_restore_propagate() {
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let (_lib, id) = make_song(&a, "Songs", "Temp").await;
    pull(&b, &a_url).await;

    // Delete on A → soft delete → syncs as an edit.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    a.songbook().songs.delete(id).await.unwrap();
    pull(&b, &a_url).await;
    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert!(
        find_song(&libs, "Temp").is_none(),
        "B hides the deleted song"
    );
    let trash = b.repository().list_trashed_presentations().await.unwrap();
    assert!(
        trash.iter().any(|t| t.name == "Temp"),
        "B shows it in trash"
    );

    // Restore on A → propagates back to live.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    a.songbook().songs.restore(id).await.unwrap();
    pull(&b, &a_url).await;
    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert!(
        find_song(&libs, "Temp").is_some(),
        "the restore propagated: B shows the song live again"
    );
}

#[tokio::test]
async fn a_fresh_peer_creates_a_never_held_recent_tombstone_as_trashed() {
    // R2 regression: `sync_should_apply`'s old `None => !peer_deleted` rule
    // treated EVERY tombstone the same when we hold no local row at all --
    // so a fresh/re-provisioned peer's FIRST sync permanently skipped
    // anything already trashed on the peer, and the two instances' trash
    // contents diverged forever. Fix: a RECENT tombstone (younger than the
    // 30-day prune horizon) for a row we've never held must be applied --
    // created locally IN TRASH, so trash contents converge. (The companion
    // test below covers the other half: a tombstone OLDER than the
    // horizon, which is what S7 actually protects against.)
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let (_lib, id) = make_song(&a, "Songs", "Already Gone").await;
    a.songbook().songs.delete(id).await.unwrap(); // trashed BEFORE B ever learns of it

    let Pulled { applied, .. } = pull(&b, &a_url).await;
    assert_eq!(
        applied, 1,
        "a fresh peer must create a recently-trashed row it never held, in trash state"
    );
    let trash = b.repository().list_trashed_presentations().await.unwrap();
    assert!(
        trash.iter().any(|t| t.name == "Already Gone"),
        "the row lands in B's trash, not silently dropped"
    );
    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert!(
        find_song(&libs, "Already Gone").is_none(),
        "it must never appear live"
    );
}

#[tokio::test]
async fn a_tombstone_older_than_the_prune_horizon_is_never_resurrected_for_a_row_never_held() {
    // S7 regression, UPDATED for R2: `sync_should_apply`'s `local: None`
    // branch can no longer unconditionally skip every tombstone (see the
    // companion test above), so the "never resurrect an already-pruned
    // row" guarantee now rests entirely on the tombstone's AGE against the
    // 30-day prune horizon -- a genuinely pruned row's tombstone predates
    // it (real pruning never touches a fresher row). Planted directly via
    // `apply_sync_presentation`, which stores a peer's timestamp verbatim
    // (never echo) -- exactly like a real peer's `/sync` response would,
    // without needing to fast-forward 31 real days.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;

    let ancient = chrono::Utc::now() - chrono::Duration::days(31);
    let ancient_tombstone = presenter_core::SongCopy {
        sync_id: "sid-ancient-tombstone".to_string(),
        library_name: "Songs".to_string(),
        library_sync_id: None,
        name: "Old Temp".to_string(),
        updated_at: ancient,
        deleted_at: Some(ancient),
        slides: Vec::new(),
    };
    a.repository()
        .apply_sync_presentation(&ancient_tombstone, &std::collections::HashSet::new())
        .await
        .unwrap();

    // B has NEVER held this row at all.
    let Pulled { applied, .. } = pull(&b, &a_url).await;
    assert_eq!(
        applied, 0,
        "a tombstone older than the prune horizon must never be resurrected"
    );
    assert!(
        b.repository()
            .list_trashed_presentations()
            .await
            .unwrap()
            .is_empty(),
        "no trash row must appear"
    );
    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert!(
        find_song(&libs, "Old Temp").is_none(),
        "the song must not appear live either"
    );
}

#[tokio::test]
async fn a_single_broken_song_never_aborts_the_whole_sync_cycle() {
    // #558 round-4 U1(b): the round used `?` on the per-song fetch
    // (send/error_for_status/json), so ONE song's fetch failing (here: a
    // corrupted stored slide id that can NEVER parse as a UUID -- a
    // failure independent of U1(a)'s oversize-text fix, isolating THIS
    // behavior specifically) aborted the WHOLE cycle via
    // `anyhow::Result`'s early return. Every OTHER song in that cycle's
    // manifest -- whatever order it happened to come in -- silently never
    // synced, forever (retried every 30s, but the same song keeps failing
    // first). FIX: isolate each song's fetch/apply -- log + count the
    // failure and continue to the next manifest entry.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;

    let library = a.songbook().libraries.add("Songs").await.unwrap();
    let broken_pres = a
        .songbook()
        .songs
        .add(library.id, "Broken Song", None)
        .await
        .unwrap()
        .presentation;
    let _good_pres = a
        .songbook()
        .songs
        .add(library.id, "Good Song", None)
        .await
        .unwrap()
        .presentation;
    let broken_id = broken_pres.id;

    let broken_detail = a
        .songbook()
        .songs
        .read(broken_id)
        .await
        .unwrap()
        .unwrap()
        .presentation;
    let broken_slide_id = broken_detail.slides[0].id.to_string();
    use presenter_persistence::entities::slide as slide_entity;
    use sea_orm::{sea_query::Expr, ColumnTrait, EntityTrait, QueryFilter};
    slide_entity::Entity::update_many()
        .col_expr(slide_entity::Column::Id, Expr::value("not-a-uuid"))
        .filter(slide_entity::Column::Id.eq(broken_slide_id))
        .exec(a.repository().connection())
        .await
        .unwrap();

    let Pulled {
        pulled,
        applied,
        errors,
    } = pull(&b, &a_url).await;
    assert_eq!(pulled, 2, "both manifest entries were attempted");
    assert_eq!(
        applied, 1,
        "the good song still applies despite the broken one"
    );
    assert_eq!(
        errors, 1,
        "the broken song's failure is counted, not silently swallowed"
    );

    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert!(
        find_song(&libs, "Good Song").is_some(),
        "the good song must sync even though another manifest entry 500s"
    );
    assert!(
        find_song(&libs, "Broken Song").is_none(),
        "the broken song's row never applies (its fetch permanently fails)"
    );
}

#[tokio::test]
async fn lww_newer_edit_wins_in_a_two_sided_conflict() {
    // Same song shared by both, then edited on both — the newer edit wins.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let b_url = serve(b.clone()).await;
    let (_la, ia) = make_song(&a, "Songs", "Conflict").await;
    // B pulls A so both share the sync_id.
    pull(&b, &a_url).await;

    // Edit B first, then A later (A is newer).
    let libs = b.songbook().libraries.read_all().await.unwrap();
    let bp = find_song(&libs, "Conflict").expect("B holds the song");
    edit_first_slide(&b, bp.id, "B edit").await;
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    edit_first_slide(&a, ia, "A edit (newer)").await;

    // Reconcile both ways; A's newer edit must win everywhere.
    pull(&a, &b_url).await;
    pull(&b, &a_url).await;

    for st in [&a, &b] {
        let libs = st.songbook().libraries.read_all().await.unwrap();
        let p = find_song(&libs, "Conflict").expect("song present on both");
        assert_eq!(
            p.slides[0].content.main.value(),
            "A edit (newer)",
            "the strictly newer edit wins on both instances"
        );
    }
}

#[tokio::test]
async fn fully_synced_pair_produces_zero_writes_on_next_cycle() {
    // The no-echo guard.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let b_url = serve(b.clone()).await;
    make_song(&a, "Songs", "Steady").await;
    pull(&b, &a_url).await; // B imports

    // A pulling B back must not see B's applied copy as "newer" (peer
    // timestamp was preserved verbatim on apply).
    let Pulled {
        pulled: pulled_back,
        applied: applied_back,
        ..
    } = pull(&a, &b_url).await;
    assert_eq!(applied_back, 0, "A must not re-apply its own change (echo)");
    assert_eq!(pulled_back, 0, "A must not even re-pull it");

    // Next cycle B→A: nothing newer on A → zero pulled/applied.
    let Pulled {
        pulled, applied, ..
    } = pull(&b, &a_url).await;
    assert_eq!(applied, 0, "a settled pair must not re-apply (no echo)");
    assert_eq!(pulled, 0, "a settled pair must not re-pull");
}

#[tokio::test]
async fn adopt_by_name_pairs_independently_created_copies() {
    // Both instances hold "the same song" created independently (different
    // sync_ids) — the transitional case. Sync must MERGE them, not duplicate.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let (_la, ia) = make_song(&a, "Songs", "Twin").await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let (_lb, ib) = make_song(&b, "Songs", "Twin").await; // B's copy is newer

    // A pulls B: B's copy is newer → A adopts B's identity, still ONE song.
    let b_url = serve(b.clone()).await;
    pull(&a, &b_url).await;
    let libs = a.songbook().libraries.read_all().await.unwrap();
    let twins: Vec<_> = libs
        .iter()
        .flat_map(|l| l.presentations.iter())
        .filter(|p| p.name == "Twin")
        .collect();
    assert_eq!(twins.len(), 1, "adopt-by-name must not duplicate the song");

    // And B pulling A now finds nothing newer (identities converged).
    let Pulled { applied, .. } = pull(&b, &a_url).await;
    assert_eq!(applied, 0, "converged identities produce no further writes");

    let _ = (ia, ib);
}

#[tokio::test]
async fn two_live_same_name_twins_on_one_peer_both_converge_on_the_other() {
    // #558 round-4 U2: two LIVE same-name songs on A used to serially
    // adopt onto ONE row on B within a single cycle — whichever twin was
    // processed first got CREATED, then the second twin's adopt-by-name
    // step found that just-created row as its sole live candidate and
    // overwrote its sync_id + content, silently discarding the first
    // twin. The orphaned first identity then refetched and re-adopted
    // every following cycle forever, ping-ponging content back and forth
    // while B was only ever able to hold ONE of the two twins at a time.
    // FIX: adopt-by-name is single-shot per name — a local candidate whose
    // OWN sync_id is itself present in the peer's manifest is never
    // adopted (the peer already tracks it under its own identity); the
    // second twin creates its own new row instead, so both converge in
    // one cycle.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;

    let library = a.songbook().libraries.add("Songs").await.unwrap();
    let p1 = a
        .songbook()
        .songs
        .add(library.id, "Twin Pair", None)
        .await
        .unwrap()
        .presentation;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let p2 = a
        .songbook()
        .songs
        .add(library.id, "Twin Pair", None)
        .await
        .unwrap()
        .presentation;
    let (i1, i2) = (p1.id, p2.id);

    pull(&b, &a_url).await;

    let libs = b.songbook().libraries.read_all().await.unwrap();
    let twins: Vec<_> = libs
        .iter()
        .flat_map(|l| l.presentations.iter())
        .filter(|p| p.name == "Twin Pair")
        .collect();
    assert_eq!(
        twins.len(),
        2,
        "both same-name twins must exist on B after one cycle, not just one"
    );

    // Converged identities: a second cycle must be a total no-op — the old
    // bug kept refetching and re-adopting both twins forever.
    let Pulled {
        pulled, applied, ..
    } = pull(&b, &a_url).await;
    assert_eq!(
        pulled, 0,
        "converged twins must never be refetched every cycle"
    );
    assert_eq!(
        applied, 0,
        "converged twins must never be re-applied every cycle"
    );

    let _ = (i1, i2);
}

#[tokio::test]
async fn trashing_one_of_two_independently_created_same_name_songs_never_cross_contaminates() {
    // #558 round-3 Decision B / T1, integration-matrix scenario. Unlike
    // `adopt_by_name_pairs_independently_created_copies` above (where BOTH
    // sides are still LIVE when they first sync, and adopt-by-name
    // deliberately MERGES them into one song — that behavior is
    // unchanged), this covers a peer TOMBSTONE with an unknown sync_id: A
    // trashes its own "Shared Name" song BEFORE B ever learns it existed.
    // Before Decision B, that tombstone could reach across and adopt (and
    // thereby trash) B's completely unrelated, live, same-named song.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let b_url = serve(b.clone()).await;

    let (_la, ia) = make_song(&a, "Songs", "Shared Name").await;
    edit_first_slide(&a, ia, "A's content").await;
    let (_lb, ib) = make_song(&b, "Songs", "Shared Name").await;
    edit_first_slide(&b, ib, "B's content").await;

    // A trashes its OWN copy before any sync cycle ever runs — B never
    // learns A's song existed live at all, only as a tombstone.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    a.songbook().songs.delete(ia).await.unwrap();

    // B pulls A: an unknown-sync_id TOMBSTONE arrives while B holds a LIVE
    // same-named song. It must create its OWN new trashed row, never
    // adopt B's live song by name.
    pull(&b, &a_url).await;

    let b_libs = b.songbook().libraries.read_all().await.unwrap();
    let b_own = find_song(&b_libs, "Shared Name").expect("B's own song stays live");
    let b_own_detail = b
        .songbook()
        .songs
        .read(b_own.id)
        .await
        .unwrap()
        .unwrap()
        .presentation;
    assert_eq!(
        b_own_detail.slides[0].content.main.value(),
        "B's content",
        "B's own live song is completely untouched by A's tombstone"
    );
    let b_trash = b.repository().list_trashed_presentations().await.unwrap();
    assert_eq!(
        b_trash.len(),
        1,
        "A's tombstone landed as its OWN separate trashed row, not merged onto B's song"
    );
    assert_eq!(b_trash[0].name, "Shared Name");

    // A pulls B: A's own local candidate is trashed (not live), so B's
    // live song has no live candidate to adopt-by-name onto either — it
    // is created as a brand-new live row.
    pull(&a, &b_url).await;
    let a_libs = a.songbook().libraries.read_all().await.unwrap();
    let a_songs: Vec<_> = a_libs
        .iter()
        .flat_map(|l| l.presentations.iter())
        .filter(|p| p.name == "Shared Name")
        .collect();
    assert_eq!(
        a_songs.len(),
        1,
        "A now holds exactly ONE live 'Shared Name' — B's copy (A's own is trashed)"
    );
    assert_eq!(a_songs[0].slides[0].content.main.value(), "B's content");
    let a_trash = a.repository().list_trashed_presentations().await.unwrap();
    assert_eq!(a_trash.len(), 1, "A's own copy is still trashed, untouched");

    // Restoring A's copy on B brings back A's content under A's sync_id,
    // WITHOUT touching B's own song.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    b.songbook().songs.restore(b_trash[0].id).await.unwrap();

    let b_libs_after_restore = b.songbook().libraries.read_all().await.unwrap();
    let b_songs_after_restore: Vec<_> = b_libs_after_restore
        .iter()
        .flat_map(|l| l.presentations.iter())
        .filter(|p| p.name == "Shared Name")
        .collect();
    assert_eq!(
        b_songs_after_restore.len(),
        2,
        "B now holds BOTH songs live: its own, plus the restored A copy"
    );
    let restored_content: Vec<_> = b_songs_after_restore
        .iter()
        .map(|p| p.slides[0].content.main.value())
        .collect();
    assert!(
        restored_content.contains(&"A's content"),
        "the restored song carries A's original content"
    );
    assert!(
        restored_content.contains(&"B's content"),
        "B's own song is untouched by the restore"
    );
}

#[tokio::test]
async fn sync_apply_invalidates_the_ableset_cache_on_the_pulling_side() {
    // #575 acceptance: a song arriving via PP<->SNV sync must become
    // AbleSet-resolvable on the pulling side WITHOUT a settings re-save.
    // Before the fix the AbleSet prefix->id cache never noticed a sync-applied
    // change at all.
    //
    // The cache MUST be built NON-EMPTY before the sync cycle: an empty
    // cache is already force-rebuilt on every resolve regardless of this
    // fix (`ensure_ableset_cache`'s `cache.entries.is_empty()` escape
    // hatch), which would make an empty-cache test pass even without the
    // fix — a false negative.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;

    // B already tracks a library named "Songs" via AbleSet and has an
    // EXISTING song resolved into a non-empty cache.
    let (_lib_id, existing_id) = make_song(&b, "Songs", "099 Existing").await;
    let draft = presenter_core::AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: 39051,
        http_port: 80,
        library_name: "Songs".to_string(),
        song_prefix_length: 3,
    };
    b.update_ableset_settings(
        draft,
        presenter_persistence::SettingsAuditSource::HttpSetter,
        "test",
    )
    .await
    .unwrap();
    assert_eq!(
        b.resolve_ableset_presentation("099").await.unwrap(),
        Some(existing_id),
        "cache must be non-empty before the sync cycle — this is what proves the fix"
    );

    // A NEW song is created on A, in a library also named "Songs" (a
    // separate row from B's — sync matches library by name).
    make_song(&a, "Songs", "001 Amazing Grace").await;

    // B pulls it via a real sync cycle — no AbleSet settings touched on B.
    let Pulled { applied, .. } = pull(&b, &a_url).await;
    assert_eq!(applied, 1, "B must pull the new song from A");

    let resolved = b
        .resolve_ableset_presentation("001")
        .await
        .expect("resolve must not error");
    assert!(
        resolved.is_some(),
        "a song that just arrived via sync must be AbleSet-resolvable without a \
         settings re-save"
    );
    let libs = b.songbook().libraries.read_all().await.unwrap();
    let synced = find_song(&libs, "001 Amazing Grace").expect("synced song exists on B");
    assert_eq!(
        resolved,
        Some(synced.id),
        "resolved id must be the newly synced-in presentation"
    );
}

#[tokio::test]
async fn deleting_a_library_does_not_resurrect_via_sync() {
    // #578 RED: `delete_library` used to HARD-delete the library row and
    // cascade its presentations away with NO sync tombstone. The peer still
    // held a LIVE copy, so the very next reverse sync cycle saw a sync_id the
    // deleting side no longer held (`sync_should_apply`'s `local: None`
    // branch) and RE-CREATED the whole library + song — a permanent
    // resurrection loop (delete again, resurrect again, forever). The fix
    // SOFT-deletes (tombstones) both the library and its presentations so the
    // deletion propagates under LWW and never resurrects. Before the fix this
    // fails at the "not resurrected" assert: A's pull of B's still-live copy
    // recreates the song.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let b_url = serve(b.clone()).await;
    let (lib_id, _pres_id) = make_song(&a, "Songs", "Amazing Grace").await;

    // B pulls A → B holds a LIVE copy of the song (stored with A's timestamp,
    // no echo).
    pull(&b, &a_url).await;
    assert!(
        find_song(
            &b.songbook().libraries.read_all().await.unwrap(),
            "Amazing Grace"
        )
        .is_some(),
        "B must import the song created on A"
    );

    // Delete the whole library on A (a strictly-later timestamp than B's copy).
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    a.songbook().libraries.delete(lib_id).await.unwrap();
    assert!(
        find_song(
            &a.songbook().libraries.read_all().await.unwrap(),
            "Amazing Grace"
        )
        .is_none(),
        "the song is gone on A right after the library delete"
    );

    // A pulls B's still-live copy back. TODAY this resurrects the library +
    // song on A (RED). After the fix, A holds a strictly-NEWER tombstone for
    // that sync_id, so LWW skips it.
    pull(&a, &b_url).await;
    assert!(
        find_song(
            &a.songbook().libraries.read_all().await.unwrap(),
            "Amazing Grace"
        )
        .is_none(),
        "a library deleted on A must NOT be resurrected from B's still-live copy"
    );

    // And the deletion must PROPAGATE to B: B pulls A's presentation tombstone
    // and hides the song too.
    pull(&b, &a_url).await;
    assert!(
        find_song(
            &b.songbook().libraries.read_all().await.unwrap(),
            "Amazing Grace"
        )
        .is_none(),
        "the library deletion must propagate to B via the presentation tombstone"
    );
}

#[tokio::test]
async fn library_rename_propagates_across_sync() {
    // #578: a library rename bumps updated_at and propagates under LWW. Library
    // identity converges on the FIRST sync (reconcile_libraries creates B's
    // library carrying A's sync_id, before the presentation's ensure_library),
    // so a later rename matches by sync_id and applies IN PLACE — no duplicate
    // library, the song stays attached.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let (lib_id, _id) = make_song(&a, "Songs", "S").await;

    pull(&b, &a_url).await;
    assert!(
        b.songbook()
            .libraries
            .read_all()
            .await
            .unwrap()
            .iter()
            .any(|l| l.name == "Songs"),
        "B holds the library after the first sync"
    );

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    a.songbook()
        .libraries
        .rename(lib_id, "Gospel")
        .await
        .unwrap();

    pull(&b, &a_url).await;
    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert_eq!(
        libs.iter().filter(|l| l.name == "Gospel").count(),
        1,
        "the rename applied in place — exactly one 'Gospel', no duplicate"
    );
    assert!(
        !libs.iter().any(|l| l.name == "Songs"),
        "the old library name is gone on B"
    );
    assert!(
        find_song(&libs, "S").is_some(),
        "the song stayed attached across the library rename"
    );
}

#[tokio::test]
async fn library_delete_propagates_the_library_tombstone_to_the_peer() {
    // #578: deleting a library on A hides the library ROW on B too (the library
    // tombstone converges via /sync/libraries/manifest), not just the song.
    let a = AppState::in_memory().await.unwrap();
    let b = AppState::in_memory().await.unwrap();
    let a_url = serve(a.clone()).await;
    let (lib_id, _id) = make_song(&a, "Songs", "S").await;
    pull(&b, &a_url).await;
    assert!(b
        .songbook()
        .libraries
        .read_all()
        .await
        .unwrap()
        .iter()
        .any(|l| l.name == "Songs"));

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    a.songbook().libraries.delete(lib_id).await.unwrap();
    pull(&b, &a_url).await;

    let libs = b.songbook().libraries.read_all().await.unwrap();
    assert!(
        !libs.iter().any(|l| l.name == "Songs"),
        "the deleted library's row is hidden on the peer (library tombstone propagated)"
    );
    assert!(
        find_song(&libs, "S").is_none(),
        "and its song is hidden on the peer too"
    );
}
