use saab_link::report::page;

fn data(html: &str) -> serde_json::Value {
    let json = html.split("id=\"data\">").nth(1).unwrap().split("</script>").next().unwrap();
    serde_json::from_str(json).unwrap()
}

#[test]
fn a_recording_becomes_a_page_with_its_data() {
    let log = "(100.000) ibus 490#2000\n(101.000) ibus 490#2100\n(101.500) ibus 7AA#\n(102.000) engine 490#FFFF\n";
    let d = data(&page(log).unwrap());
    assert_eq!((&d["total"], &d["length"]), (&3.into(), &1500.into()));
    assert_eq!(d["events"], serde_json::json!([[1000, "driver door", "closed", "open"]]));
    assert_eq!(d["messages"][0]["bits"], serde_json::json!([1, 0]));
    assert_eq!(d["messages"][0]["shown"], serde_json::json!([[0, "20 00"], [1000, "21 00"]]));
    assert_eq!(d["messages"][1]["count"], 1);
}

#[test]
fn a_damaged_or_empty_recording_is_an_error() {
    for log in ["", "(1.0) ibus 490", "hello", "(9.0) ibus 490#00\n(1.0) ibus 490#00"] {
        assert!(page(log).is_err(), "{log}");
    }
}
