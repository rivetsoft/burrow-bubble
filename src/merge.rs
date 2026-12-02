//! The three-way line merge for a note changed on two devices since they last synced. Each
//! side's changes to the version both started from are kept when they touch different lines;
//! when they change the same lines, or lines next to each other, differently, there's no merge
//! and the device keeps both copies.

/// The most cells compared for the changed middle of two texts (its lines on one side times
/// its lines on the other). A longer stretch is left to a conflict copy.
const MAX_CELLS: usize = 4_000_000;

/// Lines with their endings, so a merge gives back the same bytes.
fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// For each line of `a`, the line of `b` it matches in their longest common run of lines.
fn matches(a: &[&str], b: &[&str]) -> Option<Vec<Option<usize>>> {
    let mut out = vec![None; a.len()];
    let pre = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let rest = (a.len() - pre).min(b.len() - pre);
    let post = a.iter().rev().zip(b.iter().rev()).take(rest).take_while(|(x, y)| x == y).count();
    for (i, m) in out.iter_mut().enumerate().take(pre) {
        *m = Some(i);
    }
    for k in 0..post {
        out[a.len() - 1 - k] = Some(b.len() - 1 - k);
    }
    let (am, bm) = (&a[pre..a.len() - post], &b[pre..b.len() - post]);
    let (n, m) = (am.len(), bm.len());
    if n == 0 || m == 0 {
        return Some(out);
    }
    if (n + 1) * (m + 1) > MAX_CELLS {
        return None;
    }
    // run[i * w + j]: the longest common run of lines of am[i..] and bm[j..].
    let w = m + 1;
    let mut run = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            run[i * w + j] = if am[i] == bm[j] { run[(i + 1) * w + j + 1] + 1 } else { run[(i + 1) * w + j].max(run[i * w + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if am[i] == bm[j] {
            out[pre + i] = Some(pre + j);
            i += 1;
            j += 1;
        } else if run[(i + 1) * w + j] >= run[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(out)
}

/// Merges `ours` and `theirs`, both made from `base`, or None when they changed the same
/// stretch of lines differently.
pub fn merge3(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let (o, a, b) = (lines(base), lines(ours), lines(theirs));
    let (ma, mb) = (matches(&o, &a)?, matches(&o, &b)?);
    let mut out = String::with_capacity(ours.len().max(theirs.len()));
    let (mut i, mut ja, mut jb) = (0, 0, 0);
    loop {
        // A line of the base both sides kept where they are.
        if i < o.len() && ma[i] == Some(ja) && mb[i] == Some(jb) {
            out.push_str(o[i]);
            (i, ja, jb) = (i + 1, ja + 1, jb + 1);
            continue;
        }
        // Up to the next line both kept, each side changed the base or left it.
        let k = (i..o.len()).find(|&k| ma[k].is_some() && mb[k].is_some()).unwrap_or(o.len());
        let (ea, eb) = match (ma.get(k), mb.get(k)) {
            (Some(Some(x)), Some(Some(y))) => (*x, *y),
            _ => (a.len(), b.len()),
        };
        let (was, mine, other) = (&o[i..k], &a[ja..ea], &b[jb..eb]);
        let kept = if mine == was {
            other
        } else if other == was || mine == other {
            mine
        } else {
            return None;
        };
        out.extend(kept.iter().copied());
        if k == o.len() {
            return Some(out);
        }
        (i, ja, jb) = (k, ea, eb);
    }
}

#[cfg(test)]
mod tests {
    use super::merge3;

    const BASE: &str = "# Trip\n\nFlights\n- Book seats\n\nHotel\n- Find one near the station\n\nPacking\n- Charger\n";

    #[test]
    fn edits_to_different_paragraphs_both_stay() {
        let laptop = BASE.replace("- Book seats\n", "- Book seats by the window\n");
        let phone = BASE.replace("- Charger\n", "- Charger\n- Passport\n");
        let merged = BASE.replace("- Book seats\n", "- Book seats by the window\n").replace("- Charger\n", "- Charger\n- Passport\n");
        assert_eq!(merge3(BASE, &laptop, &phone).as_deref(), Some(merged.as_str()));
        assert_eq!(merge3(BASE, &phone, &laptop).as_deref(), Some(merged.as_str()));
        // A paragraph removed on one side while another changes on the other.
        let cut = BASE.replace("Hotel\n- Find one near the station\n\n", "");
        assert_eq!(merge3(BASE, &cut, &laptop).as_deref(), Some(cut.replace("- Book seats\n", "- Book seats by the window\n").as_str()));
    }

    #[test]
    fn the_same_line_changed_two_ways_doesnt_merge() {
        let a = BASE.replace("- Book seats\n", "- Book seats by the window\n");
        let b = BASE.replace("- Book seats\n", "- Book an aisle seat\n");
        assert_eq!(merge3(BASE, &a, &b), None);
        // Lines next to each other are one stretch too.
        let c = BASE.replace("Flights\n", "Flights (Friday)\n");
        assert_eq!(merge3(BASE, &a, &c), None);
        // Both add different lines at the end.
        assert_eq!(merge3(BASE, &format!("{BASE}- Socks\n"), &format!("{BASE}- Hat\n")), None);
    }

    #[test]
    fn the_same_change_on_both_and_changes_on_one_side_only() {
        let a = BASE.replace("Packing", "To pack");
        assert_eq!(merge3(BASE, &a, &a).as_deref(), Some(a.as_str()));
        assert_eq!(merge3(BASE, BASE, &a).as_deref(), Some(a.as_str()));
        assert_eq!(merge3(BASE, &a, BASE).as_deref(), Some(a.as_str()));
        // A last line with no line ending, and empty notes.
        assert_eq!(merge3("a\nm\nb", "A\nm\nb", "a\nm\nb!").as_deref(), Some("A\nm\nb!"));
        assert_eq!(merge3("", "one\n", "").as_deref(), Some("one\n"));
        assert_eq!(merge3("", "one\n", "two\n"), None);
    }
}
