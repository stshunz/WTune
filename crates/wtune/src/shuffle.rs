//! Bolsa de pistas pendientes e historial, independientes del orden visible.
use super::lista::Entrada;
use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
#[derive(Default)]
pub struct Shuffle {
    pub enabled: bool,
    bag: Vec<usize>,
    past: VecDeque<usize>,
    future: Vec<usize>,
}
impl Shuffle {
    pub fn reset(&mut self, enabled: bool, entries: &[Entrada], current: Option<usize>) {
        *self = Self {
            enabled,
            ..Default::default()
        };
        if enabled {
            self.fill(entries, None);
            if let Some(i) = current {
                self.remove(i)
            }
        }
    }
    fn fill(&mut self, entries: &[Entrada], last: Option<usize>) {
        let state = RandomState::new();
        self.bag = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.fallo.is_none())
            .map(|(i, _)| i)
            .collect();
        for i in (1..self.bag.len()).rev() {
            let j = state.hash_one(i) as usize % (i + 1);
            self.bag.swap(i, j);
        }
        let n = self.bag.len();
        if n > 1 && self.bag.last().copied() == last {
            self.bag.swap(0, n - 1);
        }
    }
    fn remove(&mut self, i: usize) {
        if self.bag.last() == Some(&i) {
            self.bag.pop();
        } else if let Some(k) = self.bag.iter().position(|&v| v == i) {
            self.bag.swap_remove(k);
        }
    }
    pub fn record(&mut self, old: Option<usize>, i: usize) {
        if !self.enabled {
            return;
        }
        self.remove(i);
        if let Some(previous) = old.filter(|&k| k != i) {
            self.past.push_back(previous);
            if self.past.len() > 8192 {
                self.past.pop_front();
            }
        }
        self.future.clear();
    }
    pub fn peek(&self) -> Option<usize> {
        self.future.last().or(self.bag.last()).copied()
    }
    pub fn next(&mut self, entries: &[Entrada], old: Option<usize>, wrap: bool) -> Option<usize> {
        if let Some(i) = self.future.pop() {
            return Some(i);
        }
        if self.bag.is_empty() && wrap {
            self.fill(entries, old)
        }
        self.bag.pop()
    }
    pub fn previous(&mut self) -> Option<usize> {
        self.past.pop_back()
    }
    pub fn back(&mut self, prev: usize) {
        self.future.push(prev)
    }
    pub fn forward(&mut self, old: Option<usize>, i: usize) {
        if let Some(prev) = old.filter(|&p| p != i) {
            self.past.push_back(prev);
            if self.past.len() > 8192 {
                self.past.pop_front();
            }
        }
    }
}
