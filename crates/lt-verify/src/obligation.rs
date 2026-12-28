// Shared obligation/receipt model.

use crate::json::Json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Proven,
    Tested,
    Failed,
    Unknown,
    Assumed,
}

impl Status {
    pub fn as_str(&self) -> &'static str {
        match self {
            Status::Proven => "proven",
            Status::Tested => "tested",
            Status::Failed => "failed",
            Status::Unknown => "unknown",
            Status::Assumed => "assumed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assumption {
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum Ce {
    Absent,
    Null,
    Value(Json),
}

impl Ce {
    pub fn to_opt_json(&self) -> Option<Json> {
        match self {
            Ce::Absent => None,
            Ce::Null => Some(Json::Null),
            Ce::Value(j) => Some(j.clone()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Obligation {
    pub id: String,
    pub procedure: String,
    pub kind: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub status: Status,
    pub trivially_satisfied: bool,
    pub counterexample: Ce,
    pub assumptions: Vec<Assumption>,
    pub reason: Option<String>,
    pub targets: Option<Vec<Json>>,
    pub called_procedures: Option<Vec<String>>,
    pub model_only: Option<bool>,
}

impl Obligation {
    pub fn base(
        id: &str,
        procedure: &str,
        kind: &str,
        file: Option<&str>,
        line: Option<usize>,
        status: Status,
    ) -> Self {
        Obligation {
            id: id.to_string(),
            procedure: procedure.to_string(),
            kind: kind.to_string(),
            file: file.map(|s| s.to_string()),
            line,
            status,
            trivially_satisfied: false,
            counterexample: Ce::Absent,
            assumptions: Vec::new(),
            reason: None,
            targets: None,
            called_procedures: None,
            model_only: None,
        }
    }

    pub fn to_json(&self) -> Json {
        let mut fields: Vec<(String, Json)> = vec![
            ("id".to_string(), Json::Str(self.id.clone())),
            (
                "procedure".to_string(),
                Json::Str(self.procedure.clone()),
            ),
            ("kind".to_string(), Json::Str(self.kind.clone())),
        ];
        if let Some(file) = &self.file {
            fields.push(("file".to_string(), Json::Str(file.clone())));
        }
        if let Some(line) = self.line {
            fields.push(("line".to_string(), Json::Num(line as i64)));
        }
        fields.push((
            "status".to_string(),
            Json::Str(self.status.as_str().to_string()),
        ));
        fields.push((
            "trivially_satisfied".to_string(),
            Json::Bool(self.trivially_satisfied),
        ));
        if let Some(ce) = self.counterexample.to_opt_json() {
            fields.push(("counterexample".to_string(), ce));
        }
        fields.push((
            "assumptions".to_string(),
            Json::Arr(
                self.assumptions
                    .iter()
                    .map(|a| {
                        Json::obj(vec![
                            ("file", Json::Str(a.file.clone())),
                            ("line", Json::Num(a.line as i64)),
                        ])
                    })
                    .collect(),
            ),
        ));
        fields.push((
            "reason".to_string(),
            match &self.reason {
                Some(r) => Json::Str(r.clone()),
                None => Json::Null,
            },
        ));
        if let Some(targets) = &self.targets {
            fields.push(("targets".to_string(), Json::Arr(targets.clone())));
        }
        if let Some(called) = &self.called_procedures {
            fields.push((
                "called_procedures".to_string(),
                Json::Arr(called.iter().cloned().map(Json::Str).collect()),
            ));
        }
        if let Some(model_only) = self.model_only {
            fields.push(("model_only".to_string(), Json::Bool(model_only)));
        }
        Json::Obj(fields)
    }
}

pub fn cex_from_map(map: &std::collections::BTreeMap<String, String>) -> Ce {
    Ce::Value(Json::Obj(
        map.iter()
            .map(|(k, v)| (k.clone(), Json::Str(v.clone())))
            .collect(),
    ))
}
