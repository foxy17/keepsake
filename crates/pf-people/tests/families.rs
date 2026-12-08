//! Family suggestions from who is photographed together.

use pf_people::{PersonKey, family_groups, likely_couple};

const FAMILY_A: [PersonKey; 4] = [1, 2, 3, 4];
const FAMILY_B: [PersonKey; 4] = [5, 6, 7, 8];
const STRANGERS: [PersonKey; 4] = [100, 101, 102, 103];

/// Each family together in five photos, plus one photo of both families and four strangers.
fn two_families() -> Vec<Vec<PersonKey>> {
    let mut photos = Vec::new();
    for _ in 0..5 {
        photos.push(FAMILY_A.to_vec());
        photos.push(FAMILY_B.to_vec());
    }
    let mut big: Vec<PersonKey> = FAMILY_A.to_vec();
    big.extend(FAMILY_B);
    big.extend(STRANGERS);
    photos.push(big);
    photos
}

fn with_couple(photos: &[Vec<PersonKey>]) -> Vec<Vec<PersonKey>> {
    photos
        .iter()
        .map(|p| {
            let mut p = p.clone();
            p.extend([90, 91]);
            p
        })
        .collect()
}

#[test]
fn two_families_and_one_big_group_photo() {
    assert_eq!(
        family_groups(&two_families(), &[]),
        vec![FAMILY_A.to_vec(), FAMILY_B.to_vec()]
    );
}

#[test]
fn the_couple_does_not_glue_everyone_together() {
    let photos = with_couple(&two_families());
    // The big photo now holds 14 people; without the couple it is 12, so it still counts.
    assert_eq!(
        family_groups(&photos, &[90, 91]),
        vec![FAMILY_A.to_vec(), FAMILY_B.to_vec()]
    );
    assert_eq!(likely_couple(&photos), vec![90, 91]);
}

#[test]
fn one_photo_together_is_not_a_family() {
    assert!(family_groups(&[vec![10, 11]], &[]).is_empty());
    assert_eq!(
        family_groups(&[vec![10, 11], vec![11, 10]], &[]),
        vec![vec![10, 11]]
    );
    // A person listed twice in one photo still makes it one photo of two people.
    assert!(family_groups(&[vec![10, 11, 11]], &[]).is_empty());
}

#[test]
fn huge_photos_are_ignored() {
    let crowd: Vec<PersonKey> = (1..=13).collect();
    assert!(family_groups(&[crowd.clone(), crowd.clone(), crowd], &[]).is_empty());
}

#[test]
fn likely_couple_counts_photos_and_breaks_ties_to_the_lower_id() {
    assert!(likely_couple(&[]).is_empty());
    assert_eq!(likely_couple(&[vec![7, 7]]), vec![7]);
    // 3 and 9 tie on two photos each; 4 is in three. A duplicate within a photo counts once.
    let photos = vec![vec![9, 3, 4, 4], vec![4, 9, 3], vec![4, 5]];
    assert_eq!(likely_couple(&photos), vec![4, 3]);
}

#[test]
fn the_result_is_deterministic_and_sorted() {
    // Three families in an order that is not their ids', a weak tie between two of them that
    // clears the threshold, a hub-free crowd shot and noise.
    let fam_x: Vec<PersonKey> = vec![40, 12, 33];
    let fam_y: Vec<PersonKey> = vec![7, 25, 61, 2, 19];
    let fam_z: Vec<PersonKey> = vec![50, 3];
    let mut photos = Vec::new();
    for i in 0..6 {
        photos.push(fam_x.clone());
        photos.push(fam_y.clone());
        if i % 2 == 0 {
            photos.push(fam_z.clone());
        }
    }
    photos.push(vec![12, 7]);
    photos.push(vec![7, 12]);
    photos.push(vec![40, 12, 33, 7, 25, 61, 2, 19, 50, 3, 80, 81]);
    photos.push(vec![80]);
    photos.push(vec![]);

    let first = family_groups(&photos, &[]);
    assert_eq!(
        first,
        vec![vec![2, 7, 19, 25, 61], vec![3, 50], vec![12, 33, 40]]
    );
    for _ in 0..5 {
        assert_eq!(family_groups(&photos, &[]), first);
    }

    // Reordered photos, reordered people and duplicates give the same families.
    let shuffled: Vec<Vec<PersonKey>> = photos
        .iter()
        .rev()
        .map(|p| {
            let mut p: Vec<PersonKey> = p.iter().rev().copied().collect();
            if let Some(&x) = p.first() {
                p.push(x);
            }
            p
        })
        .collect();
    assert_eq!(family_groups(&shuffled, &[]), first);

    for group in &first {
        assert!(group.len() >= 2);
        assert!(group.windows(2).all(|w| w[0] < w[1]));
    }
    assert!(first.windows(2).all(|w| w[0][0] < w[1][0]));
}

#[test]
fn small_families_in_a_long_chain_merge_at_the_second_level() {
    // Twenty trios in a ring, each trio tied to the next by two of its people photographed
    // together twice. The first level finds the trios; merging them into nodes lets the second
    // level join neighbouring trios, as Louvain does on a ring of small cliques.
    // Joining neighbouring trios is Louvain's known resolution limit. This test pins it as a
    // regression check on the second level; it is not the product behaviour we want.
    let trio = |t: PersonKey| -> Vec<PersonKey> { vec![t * 10, t * 10 + 1, t * 10 + 2] };
    let mut photos = Vec::new();
    for t in 0..20 {
        for _ in 0..4 {
            photos.push(trio(t));
        }
        let next = (t + 1) % 20;
        for _ in 0..2 {
            photos.push(vec![t * 10 + 2, next * 10]);
        }
    }
    let expected: Vec<Vec<PersonKey>> = (0..10)
        .map(|pair| {
            let mut g = trio(2 * pair);
            g.extend(trio(2 * pair + 1));
            g
        })
        .collect();
    assert_eq!(family_groups(&photos, &[]), expected);
}
