//! #1022 composition presets (`m20261202_000001_stream_presets`), in their own
//! file because `entities.rs` sits near the 1000-line cap. Re-exported from
//! `entities` as `stream_preset` / `stream_preset_scene`.

pub mod stream_preset {
    use sea_orm::entity::prelude::*;

    /// A whole-composition preset; exactly one is active (`is_active = 1`).
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "stream_presets")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
        pub is_active: i32,
        pub position: i32,
        pub created_at: DateTimeWithTimeZone,
        pub updated_at: DateTimeWithTimeZone,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod stream_preset_scene {
    use sea_orm::entity::prelude::*;

    /// One scene a preset shows: its own (`stream_scenes.preset_id` = this
    /// preset) or linked from its owner. FK CASCADE on both the preset and the
    /// scene; `forked_from_scene_id` is SET NULL when that scene goes.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "stream_preset_scenes")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub preset_id: i32,
        pub scene_id: i32,
        pub position: i32,
        /// The scene's activation when the preset was last switched away from
        /// (base: it was the output's base; overlay: it was on).
        pub remembered_active: i32,
        pub forked_from_scene_id: Option<i32>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
