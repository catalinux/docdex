fn main() {
    let mut build = cc::Build::new();
    build.std("c11").include("src");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build.flag("/utf-8");
    }
    build.files(["src/parser.c", "src/scanner.c"]);
    build.compile("tree-sitter-scss-modern");
    println!("cargo:rerun-if-changed=src");
}
