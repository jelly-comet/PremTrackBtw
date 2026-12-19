//! Lists networked fields of a class whose name contains a filter.
//! usage: fields <demo> <class> [filter]
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let p = awpy::Parser::from_file(std::path::Path::new(&a[1]))?;
    let ctx = p.parse_init()?;
    let ser = ctx.serializers().get(&a[2]).expect("class");
    let filter = a.get(3).map(|s| s.to_lowercase()).unwrap_or_default();
    for f in &ser.fields {
        let name = format!("{}{}", f.send_node.as_deref().map(|n| format!("{n}.")).unwrap_or_default(), f.var_name);
        if name.to_lowercase().contains(&filter) {
            println!("{name}  : {}  ser={:?}", f.var_type, f.field_serializer_name);
        }
    }
    Ok(())
}
