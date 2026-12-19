fn main() {
    #[cfg(target_os = "windows")]
    {
        let pkg_version = env!("CARGO_PKG_VERSION");
        let manifest = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{pkg_version}.0" processorArchitecture="*" name="GreenDiary.Clim8" type="win32"/>
  <description>Clim8 Weather Card for Windows</description>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
</assembly>"#
        );

        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/clim8.ico");
        res.set("ProductName", "Clim8");
        res.set("FileDescription", "Clim8 Weather Card for Windows");
        res.set("LegalCopyright", "GreenDiary");
        res.set_manifest(&manifest);
        res.compile().expect("Failed to compile Windows resources");
    }
}
