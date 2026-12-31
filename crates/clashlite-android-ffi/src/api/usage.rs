//! Keep status polling small. The foreground details panel gets the dated,
//! directional history once per local day and only two counters thereafter.
use super::{Value, json};
use clashlite::traffic::Summary;

pub(super) fn details(traffic: &Summary, today: i64, cached: Option<i64>) -> Option<Value> {
    let last = traffic.days.last()?.0;
    if last != today {
        return None;
    }
    let mut data = json!({"day":last,"today":traffic.today,"month":traffic.month});
    if cached != Some(last) {
        data["previous"] = json!(
            traffic.days[..traffic.days.len() - 1]
                .iter()
                .rev()
                .take(29)
                .collect::<Vec<_>>()
        );
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::traffic::History;

    #[test]
    fn abnormally_stale_or_initial_traffic_never_masquerades_as_zero() {
        assert!(details(&Summary::default(), 10, None).is_none());
        let s = Summary {
            days: vec![(9, 4, 7)],
            ..Default::default()
        };
        assert!(details(&s, 10, Some(9)).is_none());
        assert!(details(&s, 8, Some(9)).is_none());
    }

    #[test]
    fn date_bound_history_keeps_both_directions_and_rolls_the_month() {
        let dir = tempfile::tempdir().unwrap();
        let mut history = History::load(dir.path());
        history.add(19780, 2, 3);
        history.add(19782, 100, 81); // 2024-02-29
        let summary = history.summary(19782);
        let full = details(&summary, 19782, None).unwrap();
        assert_eq!(full["today"], json!([100, 81]));
        assert_eq!(full["month"], json!([102, 84]));
        assert_eq!(full["previous"].as_array().unwrap().len(), 29);
        assert_eq!(full["previous"][0], json!([19781, 0, 0]));
        assert_eq!(full["previous"][1], json!([19780, 2, 3]));
        history.add(19782, 250, 9);
        let update = details(&history.summary(19782), 19782, Some(19782)).unwrap();
        assert_eq!(update["today"], json!([350, 90]));
        assert!(update.get("previous").is_none());
        assert!(update.to_string().len() < full.to_string().len() / 2);
        let next = details(&history.summary(19783), 19783, Some(19782)).unwrap();
        assert_eq!(next["month"], json!([0, 0]));
        assert_eq!(next["previous"][0], json!([19782, 350, 90]));
    }
}
