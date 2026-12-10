use crate::{
    capture::{self, Sample},
    decode::{self, Category, Decoded},
    resolver,
};
use crossterm::{
    event::{self, Event, KeyEventKind},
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
use unicode_width::UnicodeWidthChar;

const HISTORY_CAPACITY: usize = 100_000;
const UI_QUEUE_CAPACITY: usize = 8_192;
const PROCESS_NAME_CACHE_CAPACITY: usize = 100_000;
const MODULE_RANGE_CACHE_CAPACITY: usize = 8_192;
const CODE_CACHE_CAPACITY: usize = 32_768;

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
    let (sender, receiver) = mpsc::sync_channel::<Sample>(UI_QUEUE_CAPACITY);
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
    let mut process_names = HashMap::<(u32, u64), (String, Instant)>::new();
    let mut module_ranges = HashMap::<(u32, u64), (Vec<resolver::ModuleRange>, Instant)>::new();
    let mut kernel_ranges = None::<(Vec<resolver::ModuleRange>, Instant)>;
    let mut code_cache = HashMap::<
        (
            u32,
            Option<u64>,
            u64,
            Option<u64>,
            Option<i64>,
            Option<u32>,
            Option<u32>,
        ),
        (Option<Decoded>, &'static str),
    >::new();
    let mut controls = crate::ui_controls::UiState::new(initial_speed, initial_color);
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
        let elapsed_slots = if controls.speed == u64::MAX {
            batch.len()
        } else {
            (last_display_slot.elapsed().as_secs_f64() * controls.speed as f64).floor() as usize
        };
        let selected = elapsed_slots.min(batch.len());
        if controls.speed == u64::MAX {
            last_display_slot = Instant::now();
        } else if elapsed_slots > 0 {
            last_display_slot +=
                Duration::from_secs_f64(elapsed_slots as f64 / controls.speed as f64);
        }
        skipped += (batch.len() - selected) as u64;
        let batch_len = batch.len();
        for position in 0..selected {
            let index = position * batch_len / selected.max(1);
            let sample = batch[index.min(batch_len - 1)].clone();
            let process_identity = (
                sample.process_id,
                sample.process_generation.unwrap_or_default(),
            );
            let process = if sample.process_id == 0
                || sample.process_generation.is_none()
                || !sample.thread_generation.is_some_and(|generation| {
                    capture::is_active_thread_lifetime(
                        sample.thread_id,
                        sample.process_id,
                        generation,
                    )
                }) {
                "Unknown".into()
            } else if let Some((cached, checked)) = process_names.get(&process_identity)
                && checked.elapsed() < Duration::from_secs(5)
            {
                cached.clone()
            } else {
                let refreshed = if sample.process_generation.is_some_and(|generation| {
                    capture::is_active_process_generation(sample.process_id, generation)
                }) && sample.thread_generation.is_some_and(|generation| {
                    capture::is_active_thread_lifetime(
                        sample.thread_id,
                        sample.process_id,
                        generation,
                    )
                }) {
                    resolver::process_name(sample.process_id)
                } else {
                    "Unknown".into()
                };
                if process_names.len() >= PROCESS_NAME_CACHE_CAPACITY
                    && !process_names.contains_key(&process_identity)
                {
                    process_names.clear();
                }
                process_names.insert(process_identity, (refreshed.clone(), Instant::now()));
                refreshed
            };
            if sample.instruction_pointer & (1u64 << 63) != 0 {
                kernel_address_samples += 1;
            } else {
                user_address_samples += 1;
            }
            let module = resolve_module(&mut module_ranges, &mut kernel_ranges, &sample);
            let key = (
                sample.process_id,
                sample.process_generation,
                sample.instruction_pointer,
                module.as_ref().map(|module| module.base),
                module.as_ref().and_then(|module| module.loaded_at_raw),
                module.as_ref().and_then(|module| module.timestamp),
                module.as_ref().and_then(|module| module.checksum),
            );
            let code_modules: &[resolver::ModuleRange] = module.as_slice();
            let (decoded, source) = if let Some(value) = code_cache.get(&key) {
                (value.0.clone(), value.1)
            } else {
                let resolved = resolver::resolve_instruction_bytes(&sample, code_modules);
                let value = match resolved {
                    Ok(code) => (
                        decode::decode_bitness(
                            code.bitness,
                            sample.instruction_pointer,
                            &code.bytes,
                        ),
                        code.source,
                    ),
                    Err(_) => (None, "Unresolved"),
                };
                if code_cache.len() >= CODE_CACHE_CAPACITY {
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
            if controls.frozen {
                controls.selected_from_end = controls
                    .selected_from_end
                    .saturating_add(1)
                    .min(history.len().saturating_sub(1));
            }
            history.push_back(Row {
                sequence: next_sequence,
                sample,
                process,
                module: module.map_or_else(|| "Unknown".into(), |module| module.name),
                decoded,
                source,
            });
            next_sequence = next_sequence.saturating_add(1);
        }

        if event::poll(Duration::from_millis(20))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
            && !controls.handle_key(key, history.len())
        {
            break;
        }
        terminal.draw(|frame| {
            let areas = layout_areas(frame.area(), controls.details);
            let speed_label = if controls.speed == u64::MAX { "MAX".to_string() } else { controls.speed.to_string() };
            let address_total = user_address_samples + kernel_address_samples;
            let kernel_percent = kernel_address_samples
                .saturating_mul(100)
                .checked_div(address_total)
                .unwrap_or(0);
            let sampled_processes = process_names.keys().filter(|(pid, _)| *pid != 0).count();
            let title = format!("CPU OBSERVER v1.0.0   {}   {} samples/s ETW   display {speed_label}/s   CPUs {}   sampled PIDs {sampled_processes}   kernel IPs {kernel_percent}% (address heuristic)   decoded {decoded_total}   shown {displayed}   skipped {skipped}   evicted {history_evicted}   queue drops {}   received {received}", if controls.frozen { "FROZEN" } else { "LIVE" }, observed_rate, std::thread::available_parallelism().map(usize::from).unwrap_or(1), capture::queue_overflow_count());
            frame.render_widget(Paragraph::new(title).block(Block::default().borders(Borders::ALL).title("System-wide sampled profile")), areas[0]);
            let height = areas[1].height.saturating_sub(2) as usize;
            let end = if controls.frozen { history.len().saturating_sub(controls.selected_from_end) } else { history.len() };
            let start = end.saturating_sub(height);
            let mut lines = Vec::new();
            for row in history.iter().skip(start).take(end.saturating_sub(start)) {
                if row.sequence > highest_displayed_sequence {
                    highest_displayed_sequence = row.sequence;
                    displayed += 1;
                }
                let ip = if controls.addresses { format!(" 0x{:016X}", row.sample.instruction_pointer) } else { String::new() };
                let (assembly, explanation, cat) = row.decoded.as_ref().map(|d| (d.assembly.as_str(), d.explanation.as_str(), d.category)).unwrap_or(("<unresolved>", "Instruction bytes unavailable", Category::Other));
                let style = if !controls.color { Style::default() } else { Style::default().fg(match cat { Category::Data => Color::Green, Category::Control => Color::Yellow, Category::Stack => Color::Cyan, Category::Simd => Color::Magenta, Category::System => Color::LightRed, Category::Other => if row.decoded.is_some() { Color::White } else { Color::DarkGray } }) };
                let process = fit_column(&row.process, 22);
                let module = fit_column(if controls.show_modules { row.module.as_str() } else { "" }, 18);
                let assembly = fit_column(assembly, 34);
                let mut text = format!("CPU {:02} {process} {module} TID {:>6} PID {:>6}{}  {assembly}", row.sample.logical_processor, row.sample.thread_id, row.sample.process_id, ip);
                if controls.explanations { text.push_str("  "); text.push_str(explanation); }
                lines.push(Line::from(Span::styled(text, style)));
            }
            frame.render_widget(Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title("CPU PROCESS / THREAD / ADDRESS / ASSEMBLY / EXPLANATION")), areas[1]);
            if controls.details {
                let detail = history.iter().rev().nth(controls.selected_from_end).map(|row| {
                    let bytes = row.decoded.as_ref().map(|decoded| decoded.bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" ")).unwrap_or_else(|| "unavailable".into());
                    let assembly = row.decoded.as_ref().map_or("<unresolved>", |decoded| decoded.assembly.as_str());
                    let explanation = row.decoded.as_ref().map_or("Instruction bytes unavailable", |decoded| decoded.explanation.as_str());
                    format!("IP 0x{:016X} | PID {} | TID {} | CPU {} | ETW timestamp {} | {}\nModule: {} | Source: {} | Bytes: {}\n{} — {}", row.sample.instruction_pointer, row.sample.process_id, row.sample.thread_id, row.sample.logical_processor, row.sample.timestamp_raw, row.process, row.module, row.source, bytes, assembly, explanation)
                }).unwrap_or_else(|| "No sample selected".into());
                frame.render_widget(Paragraph::new(detail).block(Block::default().borders(Borders::ALL).title("Selected sample details")), areas[2]);
            } else {
            let help_text = if controls.help {
                "Q/Esc quit | Space freeze display only | Up/Down history | PageUp/PageDown page | Home oldest | End live | +/- speed | E explanations | C colors | A addresses | M modules | D byte details | H close help"
            } else if controls.details {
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

fn fit_column(value: &str, width: usize) -> String {
    let mut output = String::with_capacity(width);
    let mut used = 0;
    let value_width = value
        .chars()
        .map(|character| UnicodeWidthChar::width(character).unwrap_or(0))
        .sum::<usize>();
    let truncated = value_width > width && width > 0;
    let content_width = width.saturating_sub(usize::from(truncated));
    for character in value.chars() {
        let character_width = UnicodeWidthChar::width(character).unwrap_or(0);
        if used + character_width > content_width {
            break;
        }
        output.push(character);
        used += character_width;
    }
    if truncated {
        output.push('…');
        used += 1;
    }
    output.extend(std::iter::repeat_n(' ', width - used));
    output
}

fn resolve_module(
    cache: &mut HashMap<(u32, u64), (Vec<resolver::ModuleRange>, Instant)>,
    kernel_cache: &mut Option<(Vec<resolver::ModuleRange>, Instant)>,
    sample: &Sample,
) -> Option<resolver::ModuleRange> {
    let is_kernel = sample.instruction_pointer & (1u64 << 63) != 0;
    if !is_kernel && (sample.process_id == 0 || sample.process_generation.is_none()) {
        return None;
    }
    let generation = sample.process_generation.unwrap_or_default();
    let key = (sample.process_id, generation);
    let modules_for_identity = || {
        capture::loaded_images_snapshot()
            .into_iter()
            .filter(|image| {
                image.process_id == sample.process_id
                    && image.process_generation == sample.process_generation
            })
            .map(|image| resolver::ModuleRange {
                base: image.base,
                size: image.size,
                process_generation: image.process_generation,
                name: image.name,
                image_path: resolver::normalize_kernel_image_path(&image.image_path),
                timestamp: Some(image.timestamp),
                checksum: Some(image.checksum),
                loaded_at_raw: Some(image.loaded_at_raw),
                unloaded_at_raw: image.unloaded_at_raw,
            })
            .collect::<Vec<_>>()
    };
    if is_kernel {
        if kernel_cache
            .as_ref()
            .is_none_or(|(_, checked)| checked.elapsed() >= Duration::from_secs(5))
        {
            *kernel_cache = Some((modules_for_identity(), Instant::now()));
        }
        return kernel_cache
            .as_ref()
            .and_then(|(modules, _)| {
                modules
                    .iter()
                    .find(|module| resolver::module_valid_for_sample(sample, module))
            })
            .cloned();
    }
    let refresh = cache
        .get(&key)
        .is_none_or(|(_, checked)| checked.elapsed() >= Duration::from_secs(5));
    if refresh {
        if cache.len() >= MODULE_RANGE_CACHE_CAPACITY && !cache.contains_key(&key) {
            cache.clear();
        }
        cache.insert(key, (modules_for_identity(), Instant::now()));
    }
    cache
        .get(&key)
        .and_then(|(modules, _)| {
            modules
                .iter()
                .find(|module| resolver::module_valid_for_sample(sample, module))
        })
        .cloned()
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
    fn table_columns_have_fixed_display_widths() {
        assert_eq!(
            fit_column("cpuobserver_workload.exe", 22),
            "cpuobserver_workload.…"
        );
        assert_eq!(fit_column("ntdll.dll", 18), "ntdll.dll         ");
        assert_eq!(fit_column("界abcdef", 6), "界abc…");
        assert_eq!(UnicodeWidthChar::width('界'), Some(2));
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
