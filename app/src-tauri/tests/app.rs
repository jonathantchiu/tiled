use app_lib::app::is_web_link;

#[test]
fn only_web_links_open() {
    for url in ["https://a.com/x?y=1", "http://localhost:3000"] {
        assert!(is_web_link(url), "{url}");
    }
    for url in ["file:///etc/passwd", "javascript:alert(1)", "-a Calculator", "x-apple.systempreferences:", "https://a.com\n-a", "HTTP", ""] {
        assert!(!is_web_link(url), "{url}");
    }
}
