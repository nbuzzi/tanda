fn main() -> std::io::Result<()> {
    let text = std::fs::read_to_string("app.log")?;
    println!("{}", text.lines().filter(|line| line.contains(" ERROR ")).count());
    Ok(())
}
