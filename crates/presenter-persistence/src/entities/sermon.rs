//! #851 P2 sermon entity (spec §7.1), in its own file because
//! `entities.rs` sits at 927 production lines (cap 1000). Re-exported from
//! `entities` as `bible_sermon`. Every string primary key
//! is `auto_increment = false` and is written with `Entity::insert(..).exec`
//! (database skill #658: `ActiveModel::insert` cannot read a String key back).

pub mod bible_sermon {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "bible_sermons")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub presentation_id: String,
        /// `YYYY-MM-DD`, the server-local date of the service.
        pub service_date: String,
        pub default_translation_code: String,
        pub secondary_translation_code: Option<String>,
        pub author_email: Option<String>,
        /// The whole sermon as the preacher writes it (`bible::sermon::Document`).
        pub text: String,
        pub revision: i64,
        pub created_at: DateTimeWithTimeZone,
        pub updated_at: DateTimeWithTimeZone,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
