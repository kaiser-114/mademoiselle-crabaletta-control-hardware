fn main() {
    slint_build::compile("ui/app.slint").expect("Failed to compile Slint UI");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Mademoiselle Crabaletta");
        res.set("FileDescription", "Mademoiselle Crabaletta");
        res.compile()
            .expect("Failed to compile Windows icon resource");
    }
}
