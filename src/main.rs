#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Deserialize, Clone, Debug)]
struct PropertySimilarity {
    symptom_onset: f64,
    diagnosis: f64,
    medication: f64,
    gender: f64,
    age_category: f64,
    visit: f64,
}

#[derive(Deserialize, Clone, Debug)]
struct InputPatient {
    symptom_onset: Vec<String>,
    diagnosis: Vec<String>,
    medication: Vec<String>,
    gender: String,
    age_category: String,
    visit: String,
}

#[derive(Deserialize, Clone, Debug)]
struct GraphData {
    input_patient: InputPatient,
    aggregated_similarity: HashMap<String, f64>,
    property_similarity: HashMap<String, PropertySimilarity>,
}

enum NodeData {
    Input(InputPatient),
    Entity {
        id: String,
        aggregated_score: f64,
        properties: PropertySimilarity,
    },
}

struct Node {
    id: String,
    label: String,
    pos: egui::Pos2,
    data: NodeData,
}

struct App {
    nodes: Vec<Node>,
    edges: Vec<(String, String)>,
    selected_node_id: Option<String>,

    // Concurrency wrapper to receive data from the fetch thread
    fetch_receiver: Arc<Mutex<Option<Result<GraphData, String>>>>,
    is_loaded: bool,
    error_message: Option<String>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let fetch_receiver = Arc::new(Mutex::new(None));
        let fetch_sender = fetch_receiver.clone();

        // Context clone needed to wake up the UI after the fetch completes
        let ctx = cc.egui_ctx.clone();

        // Initiate the HTTP GET request
        ehttp::fetch(ehttp::Request::get("graph_data.json"), move |response| {
            let result = match response {
                Ok(res) if res.ok => {
                    serde_json::from_slice(&res.bytes).map_err(|e| format!("JSON Parse Error: {}", e))
                }
                Ok(res) => Err(format!("HTTP Error: {} {}", res.status, res.text().unwrap_or(""))),
                Err(e) => Err(format!("Fetch Error: {}", e)),
            };

            // Store the result and tell egui to repaint
            *fetch_sender.lock().unwrap() = Some(result);
            ctx.request_repaint();
        });

        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
            selected_node_id: None,
            fetch_receiver,
            is_loaded: false,
            error_message: None,
        }
    }

    // Helper to build the graph once data arrives
    fn build_graph(&mut self, data: GraphData) {
        let mut nodes = Vec::new();
        let mut edges = Vec::new();

        let center_id = "input_patient".to_string();
        let center_pos = egui::pos2(400.0, 300.0);

        nodes.push(Node {
            id: center_id.clone(),
            label: "Patient".to_string(),
            pos: center_pos,
            data: NodeData::Input(data.input_patient),
        });

        let mut sorted_entities: Vec<(String, PropertySimilarity)> = data.property_similarity.into_iter().collect();
        sorted_entities.sort_by(|(id_a, _), (id_b, _)| {
            let score_a = data.aggregated_similarity.get(id_a).copied().unwrap_or(0.0);
            let score_b = data.aggregated_similarity.get(id_b).copied().unwrap_or(0.0);
            score_b.partial_cmp(&score_a).unwrap_or(std::cmp::Ordering::Equal)
        });

        let radius = 200.0;
        let count = sorted_entities.len() as f32;

        for (index, (entity_id, prop_sim)) in sorted_entities.into_iter().enumerate() {
            let agg_score = data.aggregated_similarity.get(&entity_id).copied().unwrap_or(0.0);
            let display_label = (index + 1).to_string();
            let angle = ((index as f32) / count) * std::f32::consts::TAU;

            let pos = egui::pos2(
                center_pos.x + radius * angle.cos(),
                center_pos.y + radius * angle.sin(),
            );

            nodes.push(Node {
                id: entity_id.clone(),
                label: display_label,
                pos,
                data: NodeData::Entity {
                    id: entity_id.clone(),
                    aggregated_score: agg_score,
                    properties: prop_sim,
                },
            });

            edges.push((center_id.clone(), entity_id));
        }

        self.nodes = nodes;
        self.edges = edges;
        self.is_loaded = true;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.is_loaded && self.error_message.is_none() {
            let fetched_result = {
                if let Ok(mut lock) = self.fetch_receiver.lock() {
                    lock.take()
                } else {
                    None
                }
            };

            if let Some(result) = fetched_result {
                match result {
                    Ok(data) => self.build_graph(data),
                    Err(e) => self.error_message = Some(e),
                }
            }
        }

        if let Some(err) = &self.error_message {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.colored_label(egui::Color32::RED, format!("Failed to load data: {}", err));
            });
            return;
        }

        if let Some(selected_id) = &self.selected_node_id {
            if let Some(node) = self.nodes.iter().find(|n| n.id == *selected_id) {
                let panel_title = if node.id == "input_patient" { "Input Patient Details" } else { "Entity Match Details" };

                // Fix to the right side, set a default width, and allow resizing
                egui::SidePanel::right("info_panel")
                    .default_width(300.0)
                    .resizable(true)
                    .show(ctx, |ui| {
                        ui.heading(panel_title);
                        ui.separator();

                        egui::ScrollArea::vertical().show(ui, |ui| {
                            match &node.data {
                                NodeData::Input(data) => {
                                    ui.label(format!("Gender: {}", data.gender));
                                    ui.label(format!("Age Category: {}", data.age_category));
                                    ui.label(format!("Visit: {}", data.visit));
                                    ui.separator();
                                    ui.label(format!("Symptoms: {}", data.symptom_onset.join(", ")));
                                    ui.label(format!("Diagnosis: {}", data.diagnosis.join(", ")));
                                    ui.label(format!("Medication: {}", data.medication.join(", ")));
                                }
                                NodeData::Entity { id, aggregated_score, properties } => {
                                    ui.label(format!("Entity ID: {}", id));
                                    ui.label(format!("Rank: {}", node.label));
                                    ui.label(format!("Overall Match Score: {:.3}", aggregated_score));
                                    ui.separator();
                                    ui.heading("Property Similarities:");
                                    egui::Grid::new("property_grid").striped(true).show(ui, |ui| {
                                        ui.label("Symptom Onset:"); ui.label(format!("{:.3}", properties.symptom_onset)); ui.end_row();
                                        ui.label("Diagnosis:"); ui.label(format!("{:.3}", properties.diagnosis)); ui.end_row();
                                        ui.label("Medication:"); ui.label(format!("{:.3}", properties.medication)); ui.end_row();
                                        ui.label("Gender:"); ui.label(format!("{:.3}", properties.gender)); ui.end_row();
                                        ui.label("Age Category:"); ui.label(format!("{:.3}", properties.age_category)); ui.end_row();
                                        ui.label("Visit:"); ui.label(format!("{:.3}", properties.visit)); ui.end_row();
                                    });
                                }
                            }
                        });
                    });
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            if !self.is_loaded {
                ui.label("Downloading graph data from server...");
                ui.spinner();
                return;
            }

            let (response, painter) = ui.allocate_painter(
                ui.available_size(),
                egui::Sense::click(),
            );

            let offset = response.rect.min.to_vec2();
            let node_radius = 35.0;

            for (start_id, end_id) in &self.edges {
                let n1 = self.nodes.iter().find(|n| n.id == *start_id);
                let n2 = self.nodes.iter().find(|n| n.id == *end_id);

                if let (Some(n1), Some(n2)) = (n1, n2) {
                    painter.line_segment(
                        [n1.pos + offset, n2.pos + offset],
                        egui::Stroke::new(2.0, egui::Color32::DARK_GRAY),
                    );
                }
            }

            for node in &self.nodes {
                let center = node.pos + offset;
                let fill_color = if Some(&node.id) == self.selected_node_id.as_ref() {
                    egui::Color32::from_rgb(200, 100, 50)
                } else if node.id == "input_patient" {
                    egui::Color32::from_rgb(50, 150, 50)
                } else {
                    egui::Color32::from_rgb(45, 120, 200)
                };

                painter.circle_filled(center, node_radius, fill_color);
                painter.circle_stroke(center, node_radius, egui::Stroke::new(2.0, egui::Color32::WHITE));
                painter.text(center, egui::Align2::CENTER_CENTER, &node.label, egui::FontId::proportional(16.0), egui::Color32::WHITE);
            }

            if response.clicked() {
                if let Some(pointer_pos) = response.interact_pointer_pos() {
                    let mut clicked_on_node = false;
                    for node in &self.nodes {
                        let center = node.pos + offset;
                        if pointer_pos.distance(center) <= node_radius {
                            self.selected_node_id = Some(node.id.clone());
                            clicked_on_node = true;
                            break;
                        }
                    }
                    if !clicked_on_node {
                        self.selected_node_id = None;
                    }
                }
            }
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions::default();
    eframe::run_native(
        "Patient Graph App",
        native_options,
        Box::new(|cc| Box::new(App::new(cc))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    eframe::WebLogger::init(log::LevelFilter::Debug).ok();
    let web_options = eframe::WebOptions::default();

    wasm_bindgen_futures::spawn_local(async {
        eframe::WebRunner::new()
            .start(
                "the_canvas_id",
                web_options,
                Box::new(|cc| Box::new(App::new(cc))),
            )
            .await
            .expect("failed to start eframe");
    });
}
