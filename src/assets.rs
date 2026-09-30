//! Runtime files embedded in the binary.
pub const RUNTIME_FILES: &[(&str, &str)] = &[
    ("runtime.js", include_str!("../runtime/runtime.js")),
    ("core.js", include_str!("../runtime/core.js")),
    ("vdom.js", include_str!("../runtime/vdom.js")),
    ("elmish.js", include_str!("../runtime/elmish.js")),
    ("client.js", include_str!("../runtime/client.js")),
];

pub fn default_index_html(entry: &str, dev: bool) -> String {
    let client = if dev { "\n    <script type=\"module\" src=\"/_elc/client.js\"></script>" } else { "" };
    format!(
        "<!doctype html>\n<html>\n  <head>\n    <meta charset=\"utf-8\" />\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n    <title>elc app</title>\n  </head>\n  <body>\n    <div id=\"root\"></div>{}\n    <script type=\"module\" src=\"/m/{}.js\"></script>\n  </body>\n</html>\n",
        client, entry
    )
}

pub const TEMPLATE_APP: &str = include_str!("../examples/counter/src/App.fs");

pub fn template_fsproj() -> String {
    "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    <TargetFramework>net8.0</TargetFramework>\n    <OutputType>Library</OutputType>\n    <NoWarn>FS0988;NU1701</NoWarn>\n  </PropertyGroup>\n  <ItemGroup>\n    <Compile Include=\"src/App.fs\" />\n  </ItemGroup>\n  <!-- Only used when building with the real toolchain (dotnet / Fable). elc ignores package references. -->\n  <ItemGroup>\n    <PackageReference Include=\"Feliz\" Version=\"3.3.3\" />\n    <PackageReference Include=\"Fable.Elmish\" Version=\"4.2.0\" />\n    <PackageReference Include=\"Fable.Elmish.React\" Version=\"5.0.0\" />\n  </ItemGroup>\n</Project>\n".to_string()
}

pub const TEMPLATE_INDEX: &str = include_str!("../examples/counter/index.html");
