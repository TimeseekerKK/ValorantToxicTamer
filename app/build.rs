fn main() {
    let icon = "assets/app.ico";
    println!("cargo:rerun-if-changed={icon}");
    println!("cargo:rerun-if-changed=dialogs.rc");
    println!("cargo:rerun-if-changed=../webui/dist");
    winresource::WindowsResource::new()
        .append_rc_content(include_str!("dialogs.rc"))
        .set_icon(icon)
        .set("ProductName", "ValorantToxicTamer")
        .set(
            "FileDescription",
            "ValorantToxicTamer · Valorant 快捷消息助手",
        )
        .compile()
        .expect("无法嵌入 Windows 应用资源");
}
