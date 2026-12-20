use std::fs;

use super::*;

#[test]
fn each_line_naming_a_file_in_shaders_is_put_in_place_and_the_rest_kept() {
    let mut asked = Vec::new();
    let expanded = put_in_place(
        "a\n\n#include \"shaders/x.wgsl\"\nb\n#include \"shaders/y.wgsl\"\n",
        |name| {
            asked.push(name.to_string());
            format!("{name} 1\n{name} 2\n")
        },
    );
    assert_eq!(
        expanded,
        "a\n\nshaders/x.wgsl 1\nshaders/x.wgsl 2\nb\nshaders/y.wgsl 1\nshaders/y.wgsl 2\n"
    );
    assert_eq!(asked, ["shaders/x.wgsl", "shaders/y.wgsl"]);
}

#[test]
fn a_file_put_in_place_ends_its_line() {
    let expanded = put_in_place(
        "#include \"shaders/x.wgsl\"\nb\n#include \"shaders/empty.wgsl\"\nc",
        |name| match name {
            "shaders/x.wgsl" => "x".to_string(),
            _ => String::new(),
        },
    );
    assert_eq!(expanded, "x\nb\n\nc\n");
}

#[test]
fn only_a_whole_line_naming_a_file_in_shaders_is_put_in_place() {
    let source = "#include <metal_stdlib>\n\
                  #include \"simd.h\"\n\
                  \x20 #include \"shaders/x.metal\"\n\
                  #include \"shaders/x.metal\" // the visualizers\n\
                  // #include \"shaders/x.metal\"\n\
                  #include \"shaders/x.metal\n";
    let expanded = put_in_place(source, |name| panic!("{name} is read"));
    assert_eq!(expanded, source);
}

#[test]
fn a_shader_is_put_together_from_the_files_beside_it_and_fails_naming_one_not_there() {
    let folder = std::env::temp_dir()
        .join("plays-tests")
        .join(format!("includes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("shaders")).unwrap();
    let shader = folder.join("shaders.wgsl");
    let included = folder.join("shaders/x.wgsl");
    fs::write(&shader, "a\n#include \"shaders/x.wgsl\"\n").unwrap();
    fs::write(&included, "x\n").unwrap();
    let put_together = expand(&shader);
    fs::remove_file(&included).unwrap();
    let failed = std::panic::catch_unwind(|| expand(&shader));
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(put_together, "a\nx\n");
    let message = *failed.unwrap_err().downcast::<String>().unwrap();
    assert!(
        message.starts_with(&format!("{}: ", included.display())),
        "{message}"
    );
}
