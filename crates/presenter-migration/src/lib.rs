pub use sea_orm_migration::prelude::*;

pub mod bible_fts_triggers;

mod m20250927_000001_create_core_tables;
mod m20260408_000001_add_preach_limit;
mod m20260410_000001_separate_bible;
mod m20260412_000001_bible_fts;
mod m20260414_000001_bible_translation_digest;
mod m20260414_000002_seed_android_stage_displays;
mod m20260420_000001_create_group_colors;
mod m20260506_000001_normalize_text_to_nfc;
mod m20260517_000001_create_settings_audit;
mod m20260517_000002_fix_legacy_ableset_defaults;
mod m20260616_000001_fix_android_stage_launch_package;
mod m20260624_000001_default_launch_to_presenter_stage;
mod m20260625_000001_add_video_sources;
mod m20260628_000001_create_resolume_push_audit;
mod m20260629_000001_add_stage_active_entry_index;
mod m20260702_000001_create_slide_stage_layouts;
mod m20260715_000001_add_presentation_sync_columns;
mod m20260717_000001_add_resolume_active_port;
mod m20260725_000001_add_library_sync_columns;
mod m20260820_000001_create_stream_tables;
mod m20260824_000001_add_stream_kind_transitions;
mod m20260918_000001_create_stream_fonts;
mod m20260918_000002_create_stream_nameplates;
mod m20260920_000001_seed_timer_output;
mod m20261014_000001_create_interpreter_tips;
mod m20261014_000002_bible_passage_markup;
mod m20261014_000003_bible_sermons;
mod m20261102_000001_bible_study_sources;
mod m20261103_000001_bible_passages_place_index;
mod m20261104_000001_bible_presentation_order_archive;
mod m20261107_000001_create_ui_usage;
mod m20261108_000001_create_study_bookmarks;
mod m20261120_000001_study_bookmark_folders;
mod m20261121_000001_create_listen_transcript;
mod m20261202_000001_stream_presets;
mod m20261208_000001_listen_transcript_translation;
mod m20261209_000001_ui_usage_kind;
mod m20261209_000002_android_stage_announce;
mod m20261214_000001_create_talk_summaries;
mod m20261217_000001_create_place_stories;
mod m20261222_000001_create_place_questions;
mod m20261223_000001_study_bookmark_passages;
mod m20261223_000002_create_study_text_translations;
mod m20261224_000001_sermon_item_text;
mod m20261226_000001_create_ai_calls;
mod m20261227_000001_sermon_text;
mod m20261228_000001_listen_transcript_words;
mod m20261228_000002_drop_sermon_items;
mod m20261229_000001_ai_call_provider_id;
mod m20261230_000001_one_ableton_setting;

pub struct Migrator;

impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20250927_000001_create_core_tables::Migration),
            Box::new(m20260408_000001_add_preach_limit::Migration),
            Box::new(m20260410_000001_separate_bible::Migration),
            Box::new(m20260412_000001_bible_fts::Migration),
            Box::new(m20260414_000001_bible_translation_digest::Migration),
            Box::new(m20260414_000002_seed_android_stage_displays::Migration),
            Box::new(m20260420_000001_create_group_colors::Migration),
            Box::new(m20260506_000001_normalize_text_to_nfc::Migration),
            Box::new(m20260517_000001_create_settings_audit::Migration),
            Box::new(m20260517_000002_fix_legacy_ableset_defaults::Migration),
            Box::new(m20260616_000001_fix_android_stage_launch_package::Migration),
            Box::new(m20260624_000001_default_launch_to_presenter_stage::Migration),
            Box::new(m20260625_000001_add_video_sources::Migration),
            Box::new(m20260628_000001_create_resolume_push_audit::Migration),
            Box::new(m20260629_000001_add_stage_active_entry_index::Migration),
            Box::new(m20260702_000001_create_slide_stage_layouts::Migration),
            Box::new(m20260715_000001_add_presentation_sync_columns::Migration),
            Box::new(m20260717_000001_add_resolume_active_port::Migration),
            Box::new(m20260725_000001_add_library_sync_columns::Migration),
            Box::new(m20260820_000001_create_stream_tables::Migration),
            Box::new(m20260824_000001_add_stream_kind_transitions::Migration),
            Box::new(m20260918_000001_create_stream_fonts::Migration),
            Box::new(m20260918_000002_create_stream_nameplates::Migration),
            Box::new(m20260920_000001_seed_timer_output::Migration),
            Box::new(m20261014_000001_create_interpreter_tips::Migration),
            Box::new(m20261014_000003_bible_sermons::Migration),
            Box::new(m20261014_000002_bible_passage_markup::Migration),
            Box::new(m20261102_000001_bible_study_sources::Migration),
            Box::new(m20261103_000001_bible_passages_place_index::Migration),
            Box::new(m20261104_000001_bible_presentation_order_archive::Migration),
            Box::new(m20261107_000001_create_ui_usage::Migration),
            Box::new(m20261108_000001_create_study_bookmarks::Migration),
            Box::new(m20261120_000001_study_bookmark_folders::Migration),
            Box::new(m20261121_000001_create_listen_transcript::Migration),
            Box::new(m20261202_000001_stream_presets::Migration),
            Box::new(m20261208_000001_listen_transcript_translation::Migration),
            Box::new(m20261209_000001_ui_usage_kind::Migration),
            Box::new(m20261209_000002_android_stage_announce::Migration),
            Box::new(m20261214_000001_create_talk_summaries::Migration),
            Box::new(m20261217_000001_create_place_stories::Migration),
            Box::new(m20261222_000001_create_place_questions::Migration),
            Box::new(m20261223_000001_study_bookmark_passages::Migration),
            Box::new(m20261223_000002_create_study_text_translations::Migration),
            Box::new(m20261224_000001_sermon_item_text::Migration),
            Box::new(m20261226_000001_create_ai_calls::Migration),
            Box::new(m20261227_000001_sermon_text::Migration),
            Box::new(m20261228_000001_listen_transcript_words::Migration),
            Box::new(m20261228_000002_drop_sermon_items::Migration),
            Box::new(m20261229_000001_ai_call_provider_id::Migration),
            Box::new(m20261230_000001_one_ableton_setting::Migration),
        ]
    }
}
