fn main() {
    slint_build::compile("ui/app.slint").unwrap();
    
    // Windows release版本不显示控制台
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("icon.png");
        // 设置为Windows应用程序（不显示控制台）
        if std::env::var("PROFILE").unwrap_or_default() == "release" {
            res.set("FileDescription", "PLC批量管理系统");
            res.set("ProductName", "ratch");
        }
        let _ = res.compile();
    }
}
