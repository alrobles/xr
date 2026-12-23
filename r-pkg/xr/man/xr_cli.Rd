\name{xr_cli}
\alias{xr_path}
\alias{xr_available}
\alias{install_xr}
\alias{xr_check}
\alias{xr_fmt}
\alias{xr_transpile_pure_r}
\alias{xr_build_cran}
\alias{xr_doc_rd}
\alias{xr_site_build}
\alias{use_xr_github_action}
\title{Interface to the 'Extended R' ('xr') Toolchain}
\description{
Thin pure-R wrappers around the MIT-licensed 'xr' CLI binary for static
gradual-contract checking, formatting, pure-R transpilation, CRAN package
building, 'Rd' generation, static site generation, and GitHub Actions setup.
}
\usage{
xr_path(required = FALSE)

xr_available()

install_xr(
  version = "v0.7.0",
  dest_dir = tools::R_user_dir("xr", "cache"),
  repo = "alrobles/xr",
  archive_dir = NULL,
  quiet = FALSE
)

xr_check(path = ".", format = c("human", "agent-json"), extra_args = character())

xr_fmt(path = ".", check = FALSE)

xr_transpile_pure_r(input, output = NULL)

xr_build_cran(pkg_dir = ".", out_dir = NULL)

xr_doc_rd(pkg_dir = ".", out_dir = NULL)

xr_site_build(dir = ".", out_dir = "site", no_eval = FALSE)

use_xr_github_action(dir = ".", version = "v0.7.0")
}
\arguments{
\item{required}{Logical; if \code{TRUE}, throws an error when \code{xr} is not found.}
\item{version}{Release tag to install or pin (for example \code{"v0.7.0"}).}
\item{dest_dir}{Destination directory for the cached binary installation.}
\item{repo}{GitHub repository slug (defaults to \code{"alrobles/xr"}).}
\item{archive_dir}{Optional local directory containing release archives and \code{SHA256SUMS*.txt} for offline installation.}
\item{quiet}{Logical; suppress installation progress messages.}
\item{path}{File or package directory path.}
\item{format}{Diagnostic output format (\code{"human"} or \code{"agent-json"}).}
\item{extra_args}{Character vector of extra CLI arguments.}
\item{check}{Logical; if \code{TRUE}, check formatting without modifying files.}
\item{input}{Input \code{.xr} file path.}
\item{output}{Optional output \code{.R} file path.}
\item{pkg_dir}{R package root directory.}
\item{out_dir}{Optional output directory path.}
\item{dir}{Project or repository root directory.}
\item{no_eval}{Logical; skip live chunk evaluation when building sites.}
}
\value{
\code{xr_path} and \code{install_xr} return a character file path.
\code{xr_available} returns a logical scalar.
\code{xr_check}, \code{xr_fmt}, \code{xr_transpile_pure_r}, \code{xr_build_cran},
\code{xr_doc_rd}, and \code{xr_site_build} return a list with integer
\code{status} and character \code{output}.
\code{use_xr_github_action} invisibly returns the workflow file path.
}
\examples{
xr_available()
tmp <- tempfile("xr-action-")
dir.create(tmp)
use_xr_github_action(tmp)
unlink(tmp, recursive = TRUE)
}
