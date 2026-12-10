//! The handle between the screen and the pipeline (F11): a sender of commands and a watch
//! receiver of the state, nothing else.

use sdl_core::{Command, ErrorInfo, Notice, State, connect};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn a_command_sent_on_the_screens_side_arrives_on_the_pipelines_side() -> TestResult {
    let (screen, mut pipeline) = connect();
    screen.commands.send(Command::AskGenresAgain)?;
    assert_eq!(
        pipeline.commands.recv().await,
        Some(Command::AskGenresAgain)
    );
    Ok(())
}

#[tokio::test]
async fn a_state_the_pipeline_publishes_is_the_one_the_screen_then_holds() -> TestResult {
    let (mut screen, pipeline) = connect();
    assert_eq!(*screen.state.borrow(), State::default());
    let published = State {
        notices: vec![Notice {
            id: 1,
            kind: sdl_core::NoticeKind::Problem,
            info: ErrorInfo {
                message: "Spotify asks to wait".into(),
                advice: "Try again in 40 s.".into(),
            },
        }],
        ..State::default()
    };
    pipeline.state.send(published.clone())?;
    screen.state.changed().await?;
    assert_eq!(*screen.state.borrow_and_update(), published);
    Ok(())
}

#[tokio::test]
async fn commands_arrive_in_the_order_the_screen_sent_them() -> TestResult {
    let (screen, mut pipeline) = connect();
    screen.commands.send(Command::KeepMounted)?;
    screen.commands.send(Command::OpenReview(None))?;
    assert_eq!(pipeline.commands.recv().await, Some(Command::KeepMounted));
    assert_eq!(
        pipeline.commands.recv().await,
        Some(Command::OpenReview(None))
    );
    Ok(())
}
