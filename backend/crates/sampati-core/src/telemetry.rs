use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

type CounterKey = (String, BTreeMap<String, String>);

#[derive(Clone, Default)]
pub struct MetricsRegistry {
    counters: Arc<Mutex<BTreeMap<CounterKey, u64>>>,
}

impl MetricsRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inc(&self, name: &str, labels: &[(&str, &str)]) {
        let mut label_map = BTreeMap::new();
        for (k, v) in labels {
            label_map.insert((*k).to_string(), (*v).to_string());
        }
        if let Ok(mut guard) = self.counters.lock() {
            let entry = guard.entry((name.to_string(), label_map)).or_insert(0);
            *entry += 1;
        }
    }

    pub fn render_prometheus(&self) -> String {
        let mut lines = Vec::new();
        if let Ok(guard) = self.counters.lock() {
            let mut seen_types = std::collections::HashSet::new();
            for ((name, labels), val) in guard.iter() {
                if seen_types.insert(name.clone()) {
                    lines.push(format!("# TYPE {name} counter"));
                }
                if labels.is_empty() {
                    lines.push(format!("{name} {val}"));
                } else {
                    let formatted_labels: Vec<String> = labels
                        .iter()
                        .map(|(k, v)| format!("{k}=\"{}\"", v.replace('"', "\\\"")))
                        .collect();
                    lines.push(format!("{name}{{{}}} {val}", formatted_labels.join(",")));
                }
            }
        }
        if lines.is_empty() {
            "# TYPE sampati_up gauge\nsampati_up 1\n".to_string()
        } else {
            format!("{}\n", lines.join("\n"))
        }
    }
}
