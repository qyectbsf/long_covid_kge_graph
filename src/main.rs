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
    #[serde(default)]
    symptom_onset: Vec<String>,
    #[serde(default)]
    diagnosis: Vec<String>,
    #[serde(default)]
    medication: Vec<String>,
    gender: Option<String>,
    age_category: Option<String>,
    visit: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
struct GraphData {
    input_patient: Option<InputPatient>,
    #[serde(default)]
    aggregated_similarity: HashMap<String, f64>,
    #[serde(default)]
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

fn distance_to_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let ap = p - a;

    let length_sq = ab.length_sq();

    // on the line
    if length_sq == 0.0 {
        return p.distance(a);
    }

    // Calculate the projection scalar t
    let t = (ap.x * ab.x + ap.y * ab.y) / length_sq;

    // Clamp t to the [0.0, 1.0] range to stay on the finite segment
    let t_clamped = t.clamp(0.0, 1.0);

    // Find the exact closest point on the segment
    let closest_point = a + ab * t_clamped;

    // Return the distance from the click to that closest point
    p.distance(closest_point)
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let fetch_receiver = Arc::new(Mutex::new(None));

        // wasm
        #[cfg(target_arch = "wasm32")]
        {
            let fetch_sender = fetch_receiver.clone();
            let ctx = cc.egui_ctx.clone();

            ehttp::fetch(ehttp::Request::get("graph_data.json"), move |response| {
                let result = match response {
                    Ok(res) if res.ok => {
                        if res.bytes.is_empty() {
                            Err("Graph data file is empty. Please run an analysis.".to_string())
                        } else {
                            serde_json::from_slice(&res.bytes).map_err(|e| format!("JSON Parse Error: {}", e))
                        }
                    }
                    Ok(res) => Err(format!("HTTP Error: {} {}", res.status, res.text().unwrap_or(""))),
                    Err(e) => Err(format!("Fetch Error: {}", e)),
                };

                *fetch_sender.lock().unwrap() = Some(result);
                ctx.request_repaint();
            });
        }

        // native
        #[cfg(not(target_arch = "wasm32"))]
        {
            let result = match std::fs::read_to_string("graph_data.json") {
                Ok(json_str) => serde_json::from_str(&json_str).map_err(|e| format!("JSON Parse Error: {}", e)),
                Err(e) => Err(format!(
                    "Failed to read local file: {} (Make sure graph_data.json is in the root of your Rust project!)",
                    e
                )),
            };
            *fetch_receiver.lock().unwrap() = Some(result);
        }

        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
            selected_node_id: None,
            fetch_receiver,
            is_loaded: false,
            error_message: None,
        }
    }

    fn build_graph(&mut self, data: GraphData) {
        let mut nodes = Vec::new();
        let mut edges = Vec::new();

        let Some(input_patient_data) = data.input_patient else {
            self.error_message = Some("No patient data found. Please run an analysis first.".to_string());
            self.is_loaded = true;
            return;
        };

        let center_id = "input_patient".to_string();
        let center_pos = egui::pos2(400.0, 300.0);

        nodes.push(Node {
            id: center_id.clone(),
            label: "Patient".to_string(),
            pos: center_pos,
            data: NodeData::Input(input_patient_data),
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

            let pos = egui::pos2(center_pos.x + radius * angle.cos(), center_pos.y + radius * angle.sin());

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
                let panel_title = if node.id == "input_patient" {
                    "Input Patient Details"
                } else {
                    "Patient Similarity Details"
                };

                // Fix to the right side, set a default width, and allow resizing
                egui::SidePanel::right("info_panel")
                    .default_width(300.0)
                    .resizable(true)
                    .show(ctx, |ui| {
                        ui.heading(panel_title);
                        ui.separator();

                        egui::ScrollArea::vertical().show(ui, |ui| match &node.data {
                            NodeData::Input(data) => {
                                ui.label(format!("Gender: {}", data.gender.as_deref().unwrap_or("Unselected")));
                                ui.label(format!("Age Category: {}", data.age_category.as_deref().unwrap_or("Unselected")));
                                ui.label(format!("Visit: {}", data.visit.as_deref().unwrap_or("Unselected")));

                                let symptoms = if data.symptom_onset.is_empty() {
                                    "None".to_string()
                                } else {
                                    data.symptom_onset.join(", ")
                                };
                                ui.label(format!("Symptoms: {}", symptoms));

                                let diagnosis = if data.diagnosis.is_empty() {
                                    "None".to_string()
                                } else {
                                    data.diagnosis.join(", ")
                                };
                                ui.label(format!("Diagnosis: {}", diagnosis));

                                let medication = if data.medication.is_empty() {
                                    "None".to_string()
                                } else {
                                    data.medication.join(", ")
                                };
                                ui.label(format!("Medication: {}", medication));
                            }
                            NodeData::Entity {
                                id,
                                aggregated_score,
                                properties,
                            } => {
                                ui.label(format!("Entity ID: {}", id));
                                ui.label(format!("Rank: {}", node.label));
                                ui.label(format!("Similarity to the input patient: {:.3}", aggregated_score));
                                ui.separator();
                                ui.heading("Property Similarities:");
                                egui::Grid::new("property_grid").striped(true).show(ui, |ui| {
                                    ui.label("Symptom Onset:");
                                    ui.label(format!("{:.3}", properties.symptom_onset));
                                    ui.end_row();
                                    ui.label("Diagnosis:");
                                    ui.label(format!("{:.3}", properties.diagnosis));
                                    ui.end_row();
                                    ui.label("Medication:");
                                    ui.label(format!("{:.3}", properties.medication));
                                    ui.end_row();
                                    ui.label("Gender:");
                                    ui.label(format!("{:.3}", properties.gender));
                                    ui.end_row();
                                    ui.label("Age Category:");
                                    ui.label(format!("{:.3}", properties.age_category));
                                    ui.end_row();
                                    ui.label("Visit:");
                                    ui.label(format!("{:.3}", properties.visit));
                                    ui.end_row();
                                });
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

            let (response, painter) = ui.allocate_painter(ui.available_size(), egui::Sense::click());

            let offset = response.rect.min.to_vec2();
            let node_radius = 35.0;

            // check if center is hovered
            let mut is_center_hovered = false;
            if let Some(mouse_pos) = response.hover_pos() {
                if let Some(center_node) = self.nodes.iter().find(|n| n.id == "input_patient") {
                    let center_screen_pos = center_node.pos + offset;
                    if mouse_pos.distance(center_screen_pos) <= node_radius {
                        is_center_hovered = true;
                    }
                }
            }

            // edge
            for (start_id, end_id) in &self.edges {
                let n1 = self.nodes.iter().find(|n| n.id == *start_id);
                let n2 = self.nodes.iter().find(|n| n.id == *end_id);
                
                if let (Some(n1), Some(n2)) = (n1, n2) {
                    let start_pos = n1.pos + offset;
                    let end_pos = n2.pos + offset;

                    let mut is_highlighted = false;

                    // Highlight if the connected node is selected (ignoring the center patient)
                    if let Some(selected_id) = &self.selected_node_id {
                        if selected_id != "input_patient" && (start_id == selected_id || end_id == selected_id) {
                            is_highlighted = true;
                        }
                    }

                    // Highlight on hover, BUT block it if the mouse is over the center node
                    if !is_center_hovered {
                        let hover_margin = 6.0;
                        if let Some(mouse_pos) = response.hover_pos() {
                            if distance_to_segment(mouse_pos, start_pos, end_pos) <= hover_margin {
                                is_highlighted = true;
                            }
                        }
                    }

                    let stroke = if is_highlighted {
                        egui::Stroke::new(4.0, egui::Color32::from_rgb(255, 200, 100))
                    } else {
                        egui::Stroke::new(2.0, egui::Color32::DARK_GRAY)
                    };

                    painter.line_segment([start_pos, end_pos], stroke);
                }
            }

            // node and halo
            for node in &self.nodes {
                let center = node.pos + offset;

                let fill_color = if node.id == "input_patient" {
                    if Some(&node.id) == self.selected_node_id.as_ref() {
                        egui::Color32::from_rgb(200, 100, 50)
                    } else {
                        egui::Color32::from_rgb(50, 150, 50)
                    }
                } else {
                    egui::Color32::from_rgb(45, 120, 200)
                };

                // main node
                if &node.label == "Patient" {
                    painter.circle_filled(center, node_radius + 10.0, fill_color);
                    painter.circle_stroke(center, node_radius + 10.0, egui::Stroke::new(2.0, egui::Color32::WHITE));
                    painter.text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        "Input Patient",
                        egui::FontId::proportional(14.0),
                        egui::Color32::WHITE,
                    );
                } else {
                    painter.circle_filled(center, node_radius, fill_color);
                    painter.circle_stroke(center, node_radius, egui::Stroke::new(2.0, egui::Color32::WHITE));
                    painter.text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        format!("Patient {}", &node.label),
                        egui::FontId::proportional(14.0),
                        egui::Color32::WHITE,
                    );
                }

                // hale
                if node.label == "1" {
                    if let NodeData::Entity { aggregated_score, .. } = &node.data {
                        let halo_radius = node_radius + (*aggregated_score as f32 * 20.0);
                        painter.circle_stroke(center, halo_radius, egui::Stroke::new(2.0, egui::Color32::from_rgb(45, 120, 200)));
                    }
                }
            }

            if response.clicked() {
                if let Some(pointer_pos) = response.interact_pointer_pos() {
                    let mut clicked_on_something = false;

                    // 1. Check Nodes First
                    for node in &self.nodes {
                        let center = node.pos + offset;
                        if pointer_pos.distance(center) <= node_radius {
                            self.selected_node_id = Some(node.id.clone());
                            clicked_on_something = true;
                            break;
                        }
                    }

                    if !clicked_on_something {
                        let edge_thickness_threshold = 10.0;

                        for (start_id, end_id) in &self.edges {
                            let n1 = self.nodes.iter().find(|n| n.id == *start_id);
                            let n2 = self.nodes.iter().find(|n| n.id == *end_id);

                            if let (Some(n1), Some(n2)) = (n1, n2) {
                                let start_pos = n1.pos + offset;
                                let end_pos = n2.pos + offset;

                                if distance_to_segment(pointer_pos, start_pos, end_pos) <= edge_thickness_threshold {
                                    self.selected_node_id = Some(end_id.clone());
                                    clicked_on_something = true;
                                    break;
                                }
                            }
                        }
                    }

                    if !clicked_on_something {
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
    eframe::run_native("Patient Graph App", native_options, Box::new(|cc| Box::new(App::new(cc))))
}

#[cfg(target_arch = "wasm32")]
fn main() {
    eframe::WebLogger::init(log::LevelFilter::Debug).ok();
    let web_options = eframe::WebOptions::default();

    wasm_bindgen_futures::spawn_local(async {
        eframe::WebRunner::new()
            .start("the_canvas_id", web_options, Box::new(|cc| Box::new(App::new(cc))))
            .await
            .expect("failed to start eframe");
    });
}
