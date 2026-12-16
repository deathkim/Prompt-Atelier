//! 탐색기와 작업 표시줄에 보이는 exe 아이콘과 제품 이름을 넣는다.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/app.ico")
            .set("ProductName", "Prompt Atelier")
            .set("FileDescription", "Prompt Atelier")
            .compile()
            .expect("failed to embed the exe icon");
    }
}
