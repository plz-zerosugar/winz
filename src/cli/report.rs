use crate::domain::plan::ArchivePlan;

pub fn format_plan_text(plan: &ArchivePlan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "planned: {}, skipped: {}, issues: {}\n",
        plan.entries.len(),
        plan.skipped.len(),
        plan.issues.len()
    ));
    for issue in &plan.issues {
        out.push_str(&format!(
            "[{}] {} ({}): {}\n",
            issue.severity.as_str(),
            issue.code.as_str(),
            issue.path,
            issue.message
        ));
    }
    out
}

pub fn format_plan_json(plan: &ArchivePlan) -> String {
    let mut out = String::new();
    out.push_str("{\"planned\":");
    out.push_str(&plan.entries.len().to_string());
    out.push_str(",\"skipped\":");
    out.push_str(&plan.skipped.len().to_string());
    out.push_str(",\"issues\":[");
    for (idx, issue) in plan.issues.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"code\":\"");
        out.push_str(issue.code.as_str());
        out.push_str("\",\"severity\":\"");
        out.push_str(issue.severity.as_str());
        out.push_str("\",\"path\":\"");
        push_json_escaped(&mut out, &issue.path);
        out.push_str("\",\"message\":\"");
        push_json_escaped(&mut out, &issue.message);
        out.push_str("\"}");
    }
    out.push_str("]}\n");
    out
}

fn push_json_escaped(out: &mut String, input: &str) {
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
}
