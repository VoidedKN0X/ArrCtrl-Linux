// SPDX-License-Identifier: GPL-3.0-only
//! Subtitles through Bazarr on movies and episodes (MediaSubtitles.kt). To be written.

use crate::ui::window::Window;

/// The Subtitles group on a movie page; hidden until a Bazarr server has the movie.
pub fn movie_group(_win: &Window, _radarr_id: i64, _imdb_id: Option<String>, _title: String, _has_file: bool) -> gtk::Widget {
    gtk::Box::new(gtk::Orientation::Vertical, 0).into()
}

/// The Subtitles group on a series page; hidden until a Bazarr server has the series.
pub fn series_group(_win: &Window, _series_id: i64, _tvdb_id: Option<i64>, _title: String) -> gtk::Widget {
    gtk::Box::new(gtk::Orientation::Vertical, 0).into()
}

/// The "Manage subtitles" row for an episode; hidden until a Bazarr server has the series.
pub fn episode_row(_win: &Window, _series_id: i64, _tvdb_id: Option<i64>, _series_title: String, _episode_id: i64, _title: String) -> gtk::Widget {
    gtk::Box::new(gtk::Orientation::Vertical, 0).into()
}
