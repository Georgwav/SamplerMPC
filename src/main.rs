// No console window behind the app on Windows; the splitter child still gets its piped stdio.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if let [first, song, folder] = arguments.as_slice()
        && first == samplermpc::split::ARGUMENT
    {
        samplermpc::split::work(song.as_ref(), folder.as_ref());
        return Ok(());
    }
    samplermpc::window::run()
}
