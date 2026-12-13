fn main() {
    #[cfg(windows)]
    {
        let icon = "../../web/admin/public/assets/ribbon-v1/favicon.ico";
        println!("cargo:rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "Keepsake")
            .set("FileDescription", "Keepsake")
            .compile()
            .expect("embed Keepsake icon");
    }
}
