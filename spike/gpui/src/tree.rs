use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct Entry {
    pub depth: usize,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Default)]
pub struct TreeState {
    pub entries: Vec<Entry>,
    pub collapsed: HashSet<usize>,
    pub visible: Vec<usize>,
    pub list_ms: Option<f64>,
    pub done: bool,
}

impl TreeState {
    pub fn status(&self) -> String {
        match (self.done, self.list_ms) {
            (true, Some(ms)) => format!("{} entradas en {:.0} ms", self.entries.len(), ms),
            _ => "listando...".into(),
        }
    }
    pub fn recompute(&mut self) {
        self.visible.clear();
        let mut skip_depth: Option<usize> = None;
        for (i, e) in self.entries.iter().enumerate() {
            if let Some(d) = skip_depth {
                if e.depth > d {
                    continue;
                }
                skip_depth = None;
            }
            self.visible.push(i);
            if e.is_dir && self.collapsed.contains(&i) {
                skip_depth = Some(e.depth);
            }
        }
    }
    pub fn toggle(&mut self, i: usize) {
        if !self.entries[i].is_dir {
            return;
        }
        if !self.collapsed.remove(&i) {
            self.collapsed.insert(i);
        }
        self.recompute();
    }
}

/// Lista el árbol en un hilo (crate `ignore`, respeta .gitignore) y mide el tiempo.
pub fn spawn_listing(state: Arc<Mutex<TreeState>>, path: String, wake: futures::channel::mpsc::UnboundedSender<usize>) {
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let mut entries = Vec::new();
        let walker = ignore::WalkBuilder::new(&path).hidden(false).git_ignore(true).git_global(false).sort_by_file_name(|a, b| a.cmp(b)).filter_entry(|e| e.file_name() != ".git").build();
        for r in walker {
            let Ok(e) = r else { continue };
            if e.depth() == 0 {
                continue;
            }
            entries.push(Entry { depth: e.depth() - 1, name: e.file_name().to_string_lossy().into_owned(), is_dir: e.file_type().map_or(false, |t| t.is_dir()) });
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.;
        let mut s = state.lock().unwrap();
        // directorios colapsados salvo el primer nivel
        s.collapsed = entries.iter().enumerate().filter(|(_, e)| e.is_dir && e.depth >= 1).map(|(i, _)| i).collect();
        s.entries = entries;
        s.list_ms = Some(ms);
        s.done = true;
        s.recompute();
        drop(s);
        let _ = wake.unbounded_send(usize::MAX);
    });
}
