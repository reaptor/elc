//! Runtime files embedded in the binary.
pub const RUNTIME_FILES: &[(&str, &str)] = &[
    ("runtime.js", include_str!("../runtime/runtime.js")),
    ("core.js", include_str!("../runtime/core.js")),
    ("feliz.js", include_str!("../runtime/feliz.js")),
    ("feliz_tables.js", include_str!("../runtime/feliz_tables.js")),
    ("elmish.js", include_str!("../runtime/elmish.js")),
    ("react.js", include_str!("../runtime/react.js")),
    ("client.js", include_str!("../runtime/client.js")),
];

pub fn default_index_html(entry: &str, dev: bool) -> String {
    let client = if dev { "\n    <script type=\"module\" src=\"/_elc/client.js\"></script>" } else { "" };
    format!(
        "<!doctype html>\n<html>\n  <head>\n    <meta charset=\"utf-8\" />\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n    <title>elc app</title>\n  </head>\n  <body>\n    <div id=\"root\"></div>{}\n    <script type=\"module\" src=\"/m/{}.js\"></script>\n  </body>\n</html>\n",
        client, entry
    )
}

/// `<link>` tags for the npm stylesheets, placed before the page's own styles (so the page can override them).
pub fn inject_css_links(html: &str, css: &[String]) -> String {
    if css.is_empty() {
        return html.to_string();
    }
    let links: String = css.iter().map(|u| format!("<link rel=\"stylesheet\" href=\"{}\" />\n", u)).collect();
    if let Some(i) = html.find("<style").or_else(|| html.find("<link")).or_else(|| html.find("</head>")) {
        format!("{}{}{}", &html[..i], links, &html[i..])
    } else {
        format!("{}{}", links, html)
    }
}

pub fn template_package_json(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).collect();
    format!(
        "{{\n  \"name\": \"{}\",\n  \"private\": true,\n  \"type\": \"module\",\n  \"dependencies\": {{\n    \"react\": \"^19.0.0\",\n    \"react-dom\": \"^19.0.0\"\n  }},\n  \"devDependencies\": {{\n    \"rolldown\": \"^1.2.0\"\n  }}\n}}\n",
        name
    )
}

pub const TEMPLATE_APP: &str = include_str!("../examples/counter/src/App.fs");

pub fn template_fsproj() -> String {
    "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    <TargetFramework>net8.0</TargetFramework>\n    <OutputType>Library</OutputType>\n    <NoWarn>FS0988;NU1701</NoWarn>\n  </PropertyGroup>\n  <ItemGroup>\n    <Compile Include=\"src/App.fs\" />\n  </ItemGroup>\n  <!-- Only used when building with the real toolchain (dotnet / Fable). elc ignores package references. -->\n  <ItemGroup>\n    <PackageReference Include=\"Feliz\" Version=\"3.3.3\" />\n    <PackageReference Include=\"Fable.Elmish\" Version=\"4.2.0\" />\n    <PackageReference Include=\"Fable.Elmish.React\" Version=\"5.0.0\" />\n  </ItemGroup>\n</Project>\n".to_string()
}

pub const TEMPLATE_INDEX: &str = include_str!("../examples/counter/index.html");
