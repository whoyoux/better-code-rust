#import <UIKit/UIKit.h>

// The PNL-12a fixture with what PNL-12b adds: a text field with the focus, a
// square that follows the finger, a list for the wheel and every orientation.
// `--still` leaves out the bar that moves in every frame.
@interface Fixture : UIResponder <UIApplicationDelegate, UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@property(nonatomic, strong) UIView *bar, *square;
@property(nonatomic, strong) UITextField *field;
@property(nonatomic, strong) UITextView *list;
@end

@interface Screen : UIViewController
@end
@implementation Screen
- (UIInterfaceOrientationMask)supportedInterfaceOrientations {
    return UIInterfaceOrientationMaskAll;
}
@end

@implementation Fixture
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    self.window.rootViewController = [Screen new];
    UIView *view = self.window.rootViewController.view;
    view.backgroundColor = UIColor.blackColor;
    [view addGestureRecognizer:[[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(tap)]];
    self.field = [[UITextField alloc] initWithFrame:CGRectMake(70, 70, 260, 36)];
    self.field.backgroundColor = UIColor.systemYellowColor;
    self.field.textColor = UIColor.blackColor;
    self.field.autocorrectionType = UITextAutocorrectionTypeNo;
    self.field.autocapitalizationType = UITextAutocapitalizationTypeNone;
    self.field.smartQuotesType = UITextSmartQuotesTypeNo;
    [view addSubview:self.field];
    self.square = [[UIView alloc] initWithFrame:CGRectMake(90, 210, 50, 50)];
    self.square.backgroundColor = UIColor.systemRedColor;
    [self.square addGestureRecognizer:[[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(pan:)]];
    [view addSubview:self.square];
    self.list = [[UITextView alloc] initWithFrame:CGRectMake(90, 360, 220, 140)];
    self.list.editable = NO;
    self.list.font = [UIFont systemFontOfSize:20];
    NSMutableString *text = [NSMutableString new];
    for (int i = 1; i <= 200; i++) [text appendFormat:@"Row %d\n", i];
    self.list.text = text;
    [view addSubview:self.list];
    [self.window makeKeyAndVisible];
    [self.field becomeFirstResponder];
    if ([NSProcessInfo.processInfo.arguments containsObject:@"--still"]) {
        self.field.tintColor = UIColor.clearColor; // the caret blinks
        return;
    }
    self.bar = [[UIView alloc] initWithFrame:CGRectMake(0, 120, 40, 60)];
    self.bar.backgroundColor = UIColor.greenColor;
    [view addSubview:self.bar];
    CADisplayLink *link = [CADisplayLink displayLinkWithTarget:self selector:@selector(step:)];
    link.preferredFrameRateRange = CAFrameRateRangeMake(60, 60, 60);
    [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
}
- (void)step:(CADisplayLink *)link {
    self.bar.center = CGPointMake(20 + (self.window.bounds.size.width - 40) * fmod(link.timestamp, 1), 150);
}
- (void)pan:(UIPanGestureRecognizer *)pan {
    self.square.center = [pan locationInView:self.square.superview];
}
- (void)tap {
    UIView *view = self.window.rootViewController.view;
    view.backgroundColor = [view.backgroundColor isEqual:UIColor.blackColor] ? UIColor.whiteColor : UIColor.blackColor;
}
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"Fixture"); }
}
