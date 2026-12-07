import { Component, type ErrorInfo, type ReactNode } from "react";
import { AlertTriangle } from "lucide-react";
import { Button } from "./Button";
import { Card } from "./Card";

interface ErrorBoundaryProps {
  children: ReactNode;
  /** A short label for what failed, e.g. "the clip editor". */
  scope: string;
  onReset?: () => void;
}

interface ErrorBoundaryState {
  error: Error | null;
}

/**
 * Keeps one broken panel from unmounting the whole app. A renderer crash used
 * to leave a blank window with no explanation; now the failing scope is named
 * and can be retried.
 */
export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(`Error in ${this.props.scope}`, error, info.componentStack);
  }

  private reset = () => {
    this.setState({ error: null });
    this.props.onReset?.();
  };

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;

    return (
      <Card className="panel error-boundary" role="alert">
        <div className="error-boundary__head">
          <AlertTriangle size={18} />
          <h2>Something went wrong in {this.props.scope}</h2>
        </div>
        <p className="error-boundary__message">{error.message}</p>
        <div className="error-boundary__actions">
          <Button variant="secondary" size="sm" onClick={this.reset}>
            Try again
          </Button>
        </div>
      </Card>
    );
  }
}
