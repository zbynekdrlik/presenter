//! What the assistant does, in the operator's words.

/// The name of a tool (`ai/tool_defs.rs` of the server) for the operator. One
/// this page does not know keeps its own name.
pub fn said(tool: &str) -> &str {
    match tool {
        "list_libraries" => "Zoznam knižníc",
        "create_library" => "Nová knižnica",
        "list_presentations" => "Zoznam piesní",
        "get_presentation" => "Čítanie piesne",
        "create_presentation" => "Nová pieseň",
        "rename_presentation" => "Nový názov piesne",
        "delete_presentation" => "Zmazanie piesne",
        "add_slide" => "Nový slajd",
        "update_slide" => "Úprava slajdu",
        "delete_slide" => "Zmazanie slajdu",
        "reorder_slides" => "Poradie slajdov",
        "trigger_slide" => "Slajd na obrazovky",
        "clear_stage" => "Zmazanie obrazoviek",
        "search_bible" => "Hľadanie v Biblii",
        "get_bible_passage" | "load_bible_verses" => "Čítanie veršov",
        "resolve_bible_slides" => "Rozdelenie veršov na slajdy",
        "list_bible_translations" => "Preklady Biblie",
        "trigger_bible_verse" => "Verš na obrazovky",
        "get_style_guide" => "Pravidlá zápisu",
        "list_bible_presentations" => "Zoznam prezentácií",
        "get_bible_presentation" => "Čítanie prezentácie",
        "create_bible_presentation" => "Nová prezentácia",
        "update_bible_presentation" => "Úprava prezentácie",
        "rename_bible_presentation" => "Nový názov prezentácie",
        "delete_bible_presentation" => "Zmazanie prezentácie",
        "delete_bible_slide" => "Zmazanie slajdu prezentácie",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::said;

    /// A new tool of the server gets its words here.
    #[test]
    fn every_tool_of_the_server_has_its_words() {
        let server = include_str!("../../../../presenter-server/src/ai/tool_defs.rs");
        let names: Vec<&str> = server
            .split("tool_def(")
            .skip(1)
            .filter_map(|call| call.trim_start().strip_prefix('"')?.split('"').next())
            .collect();
        assert!(names.len() > 20, "the server's tools were not found");
        for name in names {
            assert_ne!(said(name), name);
        }
        assert_eq!(said("a_tool_from_tomorrow"), "a_tool_from_tomorrow");
    }
}
