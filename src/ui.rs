use crate::{
    capture::{self, Sample},
    decode::{self, Category, Decoded},
    resolver,
};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};
use std::{
    collections::{HashMap, VecDeque},
    io,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const HISTORY_CAPACITY: usize = 100_000;
const DISPLAY_SPEEDS: [u64; 7] = [2, 10, 30, 120, 500, 1_000, u64::MAX];

struct Row {
    sequence: u64,
    sample: Sample,
    process: String,
    module: String,
    decoded: Option<Decoded>,
    source: &'static str,
}

pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let speed = display_speed(arg_value(args, "--speed").unwrap_or("fast")).ok_or_else(|| {
        format!(
            "unknown --speed mode: {}",
            arg_value(args, "--speed").unwrap_or("fast")
        )
    })?;
    let history_capacity = arg_value(args, "--history")
        .map(str::parse::<usize>)
        .transpose()?
        .unwrap_or(HISTORY_CAPACITY);
    if !(50_000..=1_000_000).contains(&history_capacity) {
        return Err("--history must be between 50000 and 1000000".into());
    }
    let color = !args.iter().any(|arg| arg == "--no-color");
    let (sender, receiver) = mpsc::sync_channel::<Sample>(8192);
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, EnterAlternateScreen) {
        let _ = disable_raw_mode();
        return Err(error.into());
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(error) => {
            let _ = disable_raw_mode();
            let mut stdout = io::stdout();
            let _ = execute!(stdout, LeaveAlternateScreen);
            return Err(error.into());
        }
    };
    let capture_thread = match thread::Builder::new()
        .name("cpuobserver-capture".into())
        .spawn(move || capture::run_with_samples(Duration::from_secs(24 * 60 * 60), Some(sender)))
    {
        Ok(thread) => thread,
        Err(error) => {
            let _ = disable_raw_mode();
            let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
            return Err(error.into());
        }
    };
    let outcome = ui_loop(&mut terminal, &receiver, speed, color, history_capacity);
    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    capture::request_stop();
    let capture_result = capture_thread
        .join()
        .map_err(|_| "capture thread panicked")?;
    capture_result.map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
    outcome
}

fn display_speed(name: &str) -> Option<u64> {
    Some(match name {
        "educational" => 2,
        "very-slow" => 10,
        "slow" => 30,
        "normal" => 120,
        "fast" => 500,
        "very-fast" => 1_000,
        "maximum" | "max" => u64::MAX,
        _ => return None,
    })
}

fn ui_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    receiver: &mpsc::Receiver<Sample>,
    initial_speed: u64,
    initial_color: bool,
    history_capacity: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut history = VecDeque::<Row>::with_capacity(history_capacity);
    let mut process_names = HashMap::<u32, (String, Instant)>::new();
    let mut module_ranges = HashMap::<u32, (Vec<resolver::ModuleRange>, Instant)>::new();
    let mut kernel_ranges = None::<(Vec<resolver::ModuleRange>, Instant)>;
    let mut code_cache = HashMap::<(u32, u64), (Option<Decoded>, &'static str)>::new();
    let mut frozen = false;
    let mut explanations = true;
    let mut color = initial_color;
    let mut addresses = true;
    let mut show_modules = true;
    let mut details = false;
    let mut help = false;
    let mut selected_from_end = 0usize;
    let mut received = 0u64;
    let mut displayed = 0u64;
    let mut highest_displayed_sequence = 0u64;
    let mut next_sequence = 1u64;
    let mut decoded_total = 0u64;
    let mut user_address_samples = 0u64;
    let mut kernel_address_samples = 0u64;
    let mut history_evicted = 0u64;
    let mut skipped = 0u64;
    let mut last_display_slot = Instant::now();
    let mut rate_window_start = Instant::now();
    let mut rate_window_samples = 0u64;
    let mut observed_rate = 0u64;
    let mut speed = initial_speed;
    loop {
        let mut batch: Vec<Sample> = receiver.try_iter().collect();
        let disconnected = match receiver.try_recv() {
            Ok(sample) => {
                batch.push(sample);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => true,
            Err(mpsc::TryRecvError::Empty) => false,
        };
        received += batch.len() as u64;
        rate_window_samples += batch.len() as u64;
        if rate_window_start.elapsed() >= Duration::from_secs(1) {
            observed_rate =
                (rate_window_samples as f64 / rate_window_start.elapsed().as_secs_f64()) as u64;
            rate_window_samples = 0;
            rate_window_start = Instant::now();
        }
        let elapsed_slots = if speed == u64::MAX {
            batch.len()
        } else {
            (last_display_slot.elapsed().as_secs_f64() * speed as f64).floor() as usize
        };
        let selected = elapsed_slots.min(batch.len());
        if speed == u64::MAX {
            last_display_slot = Instant::now();
        } else if elapsed_slots > 0 {
            last_display_slot += Duration::from_secs_f64(elapsed_slots as f64 / speed as f64);
        }
        skipped += (batch.len() - selected) as u64;
        let batch_len = batch.len();
        for position in 0..selected {
            let index = position * batch_len / selected.max(1);
            let sample = batch[index.min(batch_len - 1)].clone();
            let process = if let Some((cached, checked)) = process_names.get(&sample.process_id)
                && checked.elapsed() < Duration::from_secs(5)
            {
                cached.clone()
            } else {
                let refreshed = resolver::process_name(sample.process_id);
                if process_names
                    .get(&sample.process_id)
                    .is_some_and(|(old, _)| old != &refreshed)
                {
                    code_cache.retain(|(pid, _), _| *pid != sample.process_id);
                    module_ranges.remove(&sample.process_id);
                }
                process_names.insert(sample.process_id, (refreshed.clone(), Instant::now()));
                refreshed
            };
            if sample.instruction_pointer & (1u64 << 63) != 0 {
                kernel_address_samples += 1;
            } else {
                user_address_samples += 1;
            }
            let module = resolve_module(
                &mut module_ranges,
                &mut kernel_ranges,
                sample.process_id,
                sample.instruction_pointer,
            );
            let key = (sample.process_id, sample.instruction_pointer);
            let code_modules: &[resolver::ModuleRange] =
                if sample.instruction_pointer & (1u64 << 63) != 0 {
                    kernel_ranges
                        .as_ref()
                        .map_or(&[][..], |(modules, _)| modules.as_slice())
                } else {
                    module_ranges
                        .get(&sample.process_id)
                        .map_or(&[][..], |(modules, _)| modules.as_slice())
                };
            let (decoded, source) = if let Some(value) = code_cache.get(&key) {
                (value.0.clone(), value.1)
            } else {
                let resolved = resolver::resolve_instruction_bytes(&sample, code_modules);
                let value = match resolved {
                    Some(code) => (
                        decode::decode_bitness(
                            code.bitness,
                            sample.instruction_pointer,
                            &code.bytes,
                        ),
                        code.source,
                    ),
                    None => (None, "Unresolved"),
                };
                if code_cache.len() >= 32768 {
                    code_cache.clear();
                }
                code_cache.insert(key, value.clone());
                value
            };
            decoded_total += u64::from(decoded.is_some());
            if history.len() == history_capacity {
                history.pop_front();
                history_evicted += 1;
            }
            if frozen {
                selected_from_end = selected_from_end
                    .saturating_add(1)
                    .min(history.len().saturating_sub(1));
            }
            history.push_back(Row {
                sequence: next_sequence,
                sample,
                process,
                module,
                decoded,
                source,
            });
            next_sequence = next_sequence.saturating_add(1);
        }

        if event::poll(Duration::from_millis(20))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            if crate::ui_controls::is_quit_key(key) {
                break;
            }
            match key.code {
                KeyCode::Char(' ') => {
                    frozen = !frozen;
                    selected_from_end = 0;
                }
                KeyCode::Char('e') => explanations = !explanations,
                KeyCode::Char('c') => color = !color,
                KeyCode::Char('a') => addresses = !addresses,
                KeyCode::Char('m') => show_modules = !show_modules,
                KeyCode::Char('d') => details = !details,
                KeyCode::Char('h') => help = !help,
                KeyCode::Char('+') | KeyCode::Char('=') => {
                    speed = DISPLAY_SPEEDS
                        .iter()
                        .copied()
                        .find(|rate| *rate > speed)
                        .unwrap_or(u64::MAX)
                }
                KeyCode::Char('-') => {
                    speed = DISPLAY_SPEEDS
                        .iter()
                        .rev()
                        .copied()
                        .find(|rate| *rate < speed)
                        .unwrap_or(2)
                }
                KeyCode::Up => {
                    frozen = true;
                    selected_from_end = selected_from_end
                        .saturating_add(1)
                        .min(history.len().saturating_sub(1));
                }
                KeyCode::Down => {
                    selected_from_end = selected_from_end.saturating_sub(1);
                }
                KeyCode::Home => {
                    frozen = true;
                    selected_from_end = history.len().saturating_sub(1);
                }
                KeyCode::End => {
                    selected_from_end = 0;
                    frozen = false;
                }
                KeyCode::PageUp => {
                    frozen = true;
                    selected_from_end = selected_from_end
                        .saturating_add(20)
                        .min(history.len().saturating_sub(1));
                }
                KeyCode::PageDown => {
                    selected_from_end = selected_from_end.saturating_sub(20);
                }
                _ => {}
            }
        }
        terminal.draw(|frame| {
            let areas = layout_areas(frame.area(), details);
            let speed_label = if speed == u64::MAX { "MAX".to_string() } else { speed.to_string() };
            let address_total = user_address_samples + kernel_address_samples;
            let kernel_percent = kernel_address_samples
                .saturating_mul(100)
                .checked_div(address_total)
                .unwrap_or(0);
            let sampled_processes = process_names.keys().filter(|pid| **pid != 0).count();
            let title = format!("CPU OBSERVER v0.1   {}   {} samples/s ETW   display {speed_label}/s   CPUs {}   sampled PIDs {sampled_processes}   kernel IPs {kernel_percent}% (address heuristic)   decoded {decoded_total}   shown {displayed}   skipped {skipped}   evicted {history_evicted}   queue drops {}   received {received}", if frozen { "FROZEN" } else { "LIVE" }, observed_rate, std::thread::available_parallelism().map(usize::from).unwrap_or(1), capture::queue_overflow_count());
            frame.render_widget(Paragraph::new(title).block(Block::default().borders(Borders::ALL).title("System-wide sampled profile")), areas[0]);
            let height = areas[1].height.saturating_sub(2) as usize;
            let end = if frozen { history.len().saturating_sub(selected_from_end) } else { history.len() };
            let start = end.saturating_sub(height);
            let mut lines = Vec::new();
            for row in history.iter().skip(start).take(end.saturating_sub(start)) {
                if row.sequence > highest_displayed_sequence {
                    highest_displayed_sequence = row.sequence;
                    displayed += 1;
                }
                let ip = if addresses { format!(" 0x{:016X}", row.sample.instruction_pointer) } else { String::new() };
                let (assembly, explanation, cat) = row.decoded.as_ref().map(|d| (d.assembly.as_str(), d.explanation.as_str(), d.category)).unwrap_or(("<unresolved>", "Instruction bytes unavailable", Category::Other));
                let style = if !color { Style::default() } else { Style::default().fg(match cat { Category::Data => Color::Green, Category::Control => Color::Yellow, Category::Stack => Color::Cyan, Category::Simd => Color::Magenta, Category::System => Color::LightRed, Category::Other => if row.decoded.is_some() { Color::White } else { Color::DarkGray } }) };
                let mut text = format!("CPU {:02} {:<22} {:<18} TID {:>6} PID {:>6}{}  {:<34}", row.sample.logical_processor, row.process, if show_modules { row.module.as_str() } else { "" }, row.sample.thread_id, row.sample.process_id, ip, assembly);
                if explanations { text.push_str("  "); text.push_str(explanation); }
                lines.push(Line::from(Span::styled(text, style)));
            }
            frame.render_widget(Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title("CPU PROCESS / THREAD / ADDRESS / ASSEMBLY / EXPLANATION")), areas[1]);
            if details {
                let detail = history.iter().rev().nth(selected_from_end).map(|row| {
                    let bytes = row.decoded.as_ref().map(|decoded| decoded.bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" ")).unwrap_or_else(|| "unavailable".into());
                    let assembly = row.decoded.as_ref().map_or("<unresolved>", |decoded| decoded.assembly.as_str());
                    let explanation = row.decoded.as_ref().map_or("Instruction bytes unavailable", |decoded| decoded.explanation.as_str());
                    format!("IP 0x{:016X} | PID {} | TID {} | CPU {} | ETW timestamp {} | {}\nModule: {} | Source: {} | Bytes: {}\n{} — {}", row.sample.instruction_pointer, row.sample.process_id, row.sample.thread_id, row.sample.logical_processor, row.sample.timestamp_raw, row.process, row.module, row.source, bytes, assembly, explanation)
                }).unwrap_or_else(|| "No sample selected".into());
                frame.render_widget(Paragraph::new(detail).block(Block::default().borders(Borders::ALL).title("Selected sample details")), areas[2]);
            } else {
            let help_text = if help {
                "Q/Esc quit | Space freeze display only | Up/Down history | PageUp/PageDown page | Home oldest | End live | +/- speed | E explanations | C colors | A addresses | M modules | D byte details | H close help"
            } else if details {
                "D close details | E explanations | C colors | A addresses | M modules | +/- speed | arrows/page/home/end history | Space freeze | Q exit"
            } else {
                "Space freeze | +/- speed | Up/Down history | E explanation | C color | A address | M module | D details | H help | Q exit"
            };
            frame.render_widget(Paragraph::new(help_text).block(Block::default().borders(Borders::ALL).title("Controls")), areas[2]);
            }
        })?;
        if disconnected {
            break;
        }
    }
    Ok(())
}

fn arg_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn layout_areas(area: Rect, details: bool) -> [Rect; 3] {
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(if details { 7 } else { 2 }),
        ])
        .split(area);
    [areas[0], areas[1], areas[2]]
}

fn resolve_module(
    cache: &mut HashMap<u32, (Vec<resolver::ModuleRange>, Instant)>,
    kernel_cache: &mut Option<(Vec<resolver::ModuleRange>, Instant)>,
    pid: u32,
    ip: u64,
) -> String {
    if ip & (1u64 << 63) != 0 {
        if kernel_cache
            .as_ref()
            .is_none_or(|(_, checked)| checked.elapsed() >= Duration::from_secs(5))
        {
            *kernel_cache = Some((resolver::kernel_modules(), Instant::now()));
        }
        return kernel_cache
            .as_ref()
            .and_then(|(modules, _)| {
                modules.iter().find(|module| {
                    module.size > 0
                        && ip >= module.base
                        && ip < module.base.saturating_add(module.size as u64)
                })
            })
            .map(|module| module.name.clone())
            .unwrap_or_else(|| "Unknown kernel module".into());
    }
    let refresh = cache
        .get(&pid)
        .is_none_or(|(_, checked)| checked.elapsed() >= Duration::from_secs(5));
    if refresh {
        cache.insert(pid, (resolver::process_modules(pid), Instant::now()));
    }
    cache
        .get(&pid)
        .and_then(|(modules, _)| {
            modules.iter().find(|module| {
                ip >= module.base && ip < module.base.saturating_add(module.size as u64)
            })
        })
        .map(|module| module.name.clone())
        .unwrap_or_else(|| "Unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_recomputes_for_narrow_and_wide_resizes() {
        for (width, height) in [(40, 12), (120, 30), (240, 60)] {
            for details in [false, true] {
                let areas = layout_areas(Rect::new(0, 0, width, height), details);
                assert_eq!(areas.iter().map(|area| area.height).sum::<u16>(), height);
                assert!(areas.iter().all(|area| area.width == width));
            }
        }
    }

    #[test]
    fn all_documented_display_speed_modes_parse() {
        assert_eq!(display_speed("educational"), Some(2));
        assert_eq!(display_speed("very-slow"), Some(10));
        assert_eq!(display_speed("slow"), Some(30));
        assert_eq!(display_speed("normal"), Some(120));
        assert_eq!(display_speed("fast"), Some(500));
        assert_eq!(display_speed("very-fast"), Some(1_000));
        assert_eq!(display_speed("maximum"), Some(u64::MAX));
        assert_eq!(display_speed("invalid"), None);
    }
}
